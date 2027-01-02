//! The Resources page: live memory usage, safe-mode budget lines, per-feature estimates, and
//! safe-mode holds on one shared scale.
//!
//! - Live measurement (`resource_usage`) is queried only while this page is visible, every
//!   [`POLL_EVERY`] (2 s, strictly longer than the core's 1.5 s cache cooldown). Leaving the page
//!   cancels pending reads and schedules no further repaints.
//! - A memory's card reads from the top down: one large figure of what is used, the measured bar
//!   with its ruler, then what everything would take and the hatched bar of that estimate. The two
//!   bars share one [`Ruler`], and only the estimate is hatched, so they are never confused.
//! - The node graph's Resources screen draws the same card ([`show_memory`]), over the nodes of a
//!   workflow in place of the features.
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
use astarot_i18n::keys::node_graph as graph_text;
use astarot_i18n::keys::{resource_forecast as forecast_text, resource_usage as usage_text};
use astarot_i18n::tr;
use cpui::accesskit::Role;
use cpui::{Color, Font, FontWeight, IconName, LineCap, Path, Rect, Sizing, StrokeStyle, Theme, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, text_link, tint_over};
use serde_json::Value;
#[cfg(test)]
use serde_json::json;

use crate::core_link::{CoreLink, RequestSlot};
use crate::feature_switches::{Block, Feature};
use crate::io_flow::format_bytes;
use crate::setting_rows::{SliderRow, Sliders, SwitchRow, Writes, slider_row, switch_row};
use crate::settings_frame::{PageId, PageUi, block, sections};

/// Live refresh interval while the Resources page is open.
///
/// Strictly longer than `astarot_core::controller::gpu_memory::REFRESH` (1500 ms) so each tick
/// starts at most one background OS/GPU reading and keeps polling overhead negligible.
pub const POLL_EVERY: Duration = Duration::from_millis(2000);

/// The least and the most memory that can be left, in GiB, as on the Advanced settings page.
const DEDUCTION_GIB: (i64, i64) = (0, 8);

/// How high a line of the page's lists is, at the UI scaling 100%.
const LIST_ROW: f32 = 46.0;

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
    pub plugins: astarot_core::plugin::PluginResourceSummary,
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
        plugins: core.plugin_resource_summary(),
        ..Default::default()
    }
}

/// State of the Resources settings page.
#[derive(Default)]
pub struct ResourcesPage {
    writes: Writes,
    sliders: Sliders,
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
                .send_command(link, astarot_core::dispatch::CoreCommand::GetResourceUsage);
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
    pub(crate) fn snapshot(&self, config: &Config, link: Option<&CoreLink>) -> ResourcesSnapshot {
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

    /// Draws the Resources page inside `SettingsFrame`: what the GPU memory holds and how much of
    /// it safe mode may fill, what each feature is estimated to take, and what safe mode held off.
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        link: Option<&CoreLink>,
    ) -> Option<ResourcesAction> {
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

        // 1. The GPU memory, and the limit safe mode holds it to.
        page.section(ui, sections::RESOURCES_USAGE, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&text::SECTION_VRAM.to_string()}>
                    {
                        segal_cpui::view!(ui, theme, {
                            <col class="w-full py-sm gap-sm">
                                {
                                    show_vram(ui, theme, page, &snap, &mut self.preview);
                                }
                            </col>
                        });
                        rule(ui, theme);
                        self.show_safe_mode(ui, theme, page, &snap, link, &mut action);
                    }
                </setting_group>
            });
        });

        // 2. What each feature is estimated to take, on the same ruler.
        page.section(ui, sections::RESOURCES_MODELS, |ui, page| {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&text::SECTION_MODELS.to_string()}>
                    {
                        show_feature_breakdown(ui, theme, page, &snap, &mut self.preview, &mut action);
                    }
                </setting_group>
            });
        });

        // 3. What safe mode holds off now, and what it held off in this session.
        if !snap.hold_history.is_empty() {
            page.section(ui, sections::RESOURCES_HOLDS, |ui, page| {
                segal_cpui::view!(ui, theme, {
                    <setting_group title={&text::SECTION_HOLDS.to_string()}>
                        {
                            show_hold_history(ui, theme, page, &snap.hold_history);
                        }
                    </setting_group>
                });
            });
        }

        // 4. The main memory, which has a limit of its own, and the processor.
        segal_cpui::view!(ui, theme, {
            <setting_group title={&text::SECTION_RAM_CPU.to_string()}>
                <col class="w-full py-sm gap-sm">
                    {
                        show_ram(ui, theme, page, &snap, self.preview);
                        rule(ui, theme);
                        show_cpu(ui, theme, &snap);
                    }
                </col>
            </setting_group>
        });

        // 5. External plugins (unmeasured load slot) and serial execution limits (ADR-032).
        if snap.plugins.total_nodes > 0 {
            segal_cpui::view!(ui, theme, {
                <setting_group title={&text::SECTION_PLUGINS.to_string()}>
                    <col class="w-full py-sm gap-xs">
                        {
                            let p = snap.plugins;
                            let active_line = tr!(
                                text::PLUGIN_ACTIVE_SUMMARY,
                                active = p.active_nodes,
                                total = p.total_nodes
                            )
                            .to_string();
                            let serial_line = tr!(
                                text::PLUGIN_SERIAL_LIMIT,
                                depth = p.max_serial_depth,
                                limit = p.serial_stage_limit
                            )
                            .to_string();
                            let timeout_line = tr!(
                                text::PLUGIN_TIMEOUT_LIMIT,
                                chain_sec = p.chain_timeout_ms / 1000,
                                stage_sec = p.stage_timeout_ms / 1000
                            )
                            .to_string();
                            segal_cpui::view!(ui, theme, {
                                <text class="w-full text-body">{active_line}</text>
                                <text class="w-full text-body">{serial_line}</text>
                                <text class="w-full text-body">{timeout_line}</text>
                            });
                            quiet_line_with_hint(
                                ui,
                                theme,
                                &text::STATE_UNMEASURED.to_string(),
                                &text::PLUGIN_UNMEASURED.to_string(),
                            );
                        }
                    </col>
                </setting_group>
            });
        }

        action
    }

    /// The switch of safe mode and how much memory it leaves to VRChat and the other apps.
    #[allow(clippy::too_many_arguments)]
    fn show_safe_mode(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        snap: &ResourcesSnapshot,
        link: Option<&CoreLink>,
        action: &mut Option<ResourcesAction>,
    ) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let chosen = page.section(ui, sections::RESOURCES_SAFE_MODE, |ui, page| {
            let title = text::SECTION_SAFE_MODE.to_string();
            block(ui, segal_cpui::style!(theme, "w-full"), Role::Group, &title, |ui| {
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
                if snap.safe_mode {
                    page.section(ui, sections::RESOURCES_HOLDS, |ui, page| {
                        if snap.outlook.is_none()
                                || (self.test_snapshot.is_none()
                                    && (!self.cached.safe_mode
                                        || self.cached.deduction_gib != snap.deduction_gib))
                        {
                            pending_meter(ui, theme);
                        } else {
                            show_holds(ui, theme, page, snap, action);
                        }
                    });
                } else {
                    page.section(ui, sections::RESOURCES_HOLDS, |ui, page| {
                        page.tab_stop(&quiet_line_with_hint(ui, theme, &text::HOLDS_OFF.to_string(), &text::HOLDS_OFF_HINT.to_string()));
                    });
                }
                slider_row(
                    ui,
                    theme,
                    page,
                    &mut self.sliders,
                    SliderRow {
                        blocked: None,
                        id: rows::BUDGET_DEDUCTION,
                        label: adv_text::resource_budget_deduction::LABEL,
                        description: Some(adv_text::resource_budget_deduction::DESC),
                        value: snap.deduction_gib,
                        min: DEDUCTION_GIB.0,
                        max: DEDUCTION_GIB.1,
                        step: 1,
                        said: &|gib| tr!(adv_text::resource_budget_deduction::OPTION, gib = gib).to_string(),
                        disabled: !ready || self.writes.is_pending(rows::BUDGET_DEDUCTION),
                        refusal: self.writes.refusal(rows::BUDGET_DEDUCTION),
                    },
                )
            })
            .0
        });
        if let (Some(gib), Some(link)) = (chosen, link)
            && gib != snap.deduction_gib
        {
            self.writes.send_command(
                link,
                rows::BUDGET_DEDUCTION,
                astarot_core::dispatch::CoreCommand::SetResourceBudgetDeductionGib(
                    astarot_core::protocol::input::Int(Some(gib)),
                ),
            );
            ui.request_repaint();
        }
    }
}

/// The page's lengths are for the UI scaling 100%.
fn factor(theme: &SegalTheme) -> f32 {
    theme.ui_scaling_percent as f32 / 100.0
}

/// A line between the parts of one card, quieter than the edge of a control.
fn rule(ui: &mut Ui<'_>, theme: &SegalTheme) {
    ui.canvas(Sizing::FILL, 1.0).paint(|painter| {
        let (w, h) = painter.size();
        painter.rect(Rect::new(0.0, 0.0, w, h), theme.palette.border);
    });
}

fn quiet_line(ui: &mut Ui<'_>, theme: &SegalTheme, words: &str) {
    ui.text(words)
        .text_size(theme.typography.description)
        .text_color(theme.palette.secondary_text);
}

/// An "i" beside `words` with `hint` in its tooltip, which the pointer and the keyboard open. It
/// has the size of the one in a settings row and takes the keyboard like the one of a heading.
pub(crate) fn info(ui: &mut Ui<'_>, theme: &SegalTheme, words: &str, hint: &str) -> cpui::Response {
    let side = (theme.typography.description + 2.0).max(12.0);
    let shown = ui.canvas(side, side).rounded(side * 0.5).focusable().aria_role(Role::Button).aria_label(words).aria_description(hint).paint(|painter| {
        let at = painter.response();
        let color = if at.focused() || at.hovered() { theme.palette.text } else { theme.palette.description_text };
        painter.icon(IconName::Info, Rect::new(0.0, 0.0, side, side), color);
    });
    segal_cpui::tooltip(ui, theme, &shown, hint).side(cpui::Side::Bottom).align(cpui::Align::Start);
    shown
}

/// A quiet line that says how things are, with the rest of it behind its "i", which is answered.
pub(crate) fn quiet_line_with_hint(ui: &mut Ui<'_>, theme: &SegalTheme, words: &str, hint: &str) -> cpui::Response {
    line_with_hint(ui, theme, |ui| quiet_line(ui, theme, words), words, hint)
}

/// The line `words` as `draw` draws it, with `hint` behind the "i" after it, which is answered.
fn line_with_hint(ui: &mut Ui<'_>, theme: &SegalTheme, draw: impl FnOnce(&mut Ui<'_>), words: &str, hint: &str) -> cpui::Response {
    ui.row().w_fill().items_center().gap(theme.spacing.xsmall + 2.0).children(|ui| {
        draw(ui);
        info(ui, theme, words, hint)
    })
}

/// How the memory stands, in a few words: the tone, the words and what they mean.
fn standing(snap: &ResourcesSnapshot) -> (ReadoutTone, String, Option<String>) {
    let measuring = || (ReadoutTone::Info, usage_text::state::MEASURING.to_string(), None);
    match snap.usage.state {
        UsageState::Measuring => measuring(),
        UsageState::Unsupported => (ReadoutTone::Warning, usage_text::state::UNSUPPORTED.to_string(), None),
        UsageState::Failed => (ReadoutTone::Failed, usage_text::state::FAILED.to_string(), None),
        UsageState::Ready => match snap.usage.level {
            Some(UsageLevel::NearlyFull) => (
                ReadoutTone::Failed,
                usage_text::level::NEARLY_FULL.to_string(),
                Some(usage_text::level_note::NEARLY_FULL.to_string()),
            ),
            _ if snap.capacity_changed(Resource::Vram) || snap.capacity_changed(Resource::Ram) => {
                (ReadoutTone::Warning, text::CAPACITY_CHANGE_TITLE.to_string(), None)
            }
            Some(UsageLevel::OverLine) => (
                ReadoutTone::Warning,
                usage_text::level::OVER_LINE.to_string(),
                Some(usage_text::level_note::OVER_LINE.to_string()),
            ),
            _ if snap.usage.vram.as_ref().and_then(|m| m.used).is_none() => {
                (ReadoutTone::Warning, text::GPU_UNKNOWN.to_string(), None)
            }
            _ if snap.outlook.is_none() => measuring(),
            None => measuring(),
            Some(UsageLevel::Within) if matches!(snap.limits(), (None, _) | (_, None)) => {
                (ReadoutTone::Warning, text::PARTIAL_LIMITS.to_string(), None)
            }
            Some(UsageLevel::Within) => (
                ReadoutTone::Info,
                usage_text::level::WITHIN.to_string(),
                Some(usage_text::level_note::WITHIN.to_string()),
            ),
        },
    }
}

/// The words of [`standing`] on a tint of their tone, and the "i" that tells what they mean and
/// when the figures are read, which is answered.
fn show_standing(ui: &mut Ui<'_>, theme: &SegalTheme, snap: &ResourcesSnapshot) -> cpui::Response {
    let (tone, words, note) = match standing(snap) {
        (ReadoutTone::Active | ReadoutTone::Info, words, _) if snap.safe_mode && !snap.held.is_empty() =>
            (ReadoutTone::Warning, tr!(text::SAFETY_COUNT, count = snap.held.len()).to_string(), Some(words)),
        standing => standing,
    };
    let p = theme.palette;
    let (fg, bg, icon) = match tone {
        ReadoutTone::Info | ReadoutTone::Active => (p.secondary_text, p.surface_elevated, IconName::ShieldCheck),
        ReadoutTone::Warning => (p.state_warning, tint_over(p.warning_tint, p.surface), IconName::Warning),
        ReadoutTone::Failed => (p.state_failed, tint_over(p.failed_tint, p.surface), IconName::Warning),
    };
    ui.row().items_center().gap(theme.spacing.small).children(|ui| {
        let small = theme.typography.description;
        let badge = ui
            .row()
            .bg(bg)
            .rounded(theme.radii.small)
            .px(theme.spacing.small)
            .py(theme.spacing.xsmall)
            .gap(theme.spacing.xsmall)
            .items_center()
            .children_with_response(|ui| {
                ui.icon(icon).size(small).text_color(fg);
                ui.text(&words).text_size(small).font_weight(FontWeight::SEMIBOLD).text_color(fg);
            })
            .1;
        if let Some(note) = &note {
            segal_cpui::tooltip(ui, theme, &badge, note);
        }
        // The keyboard does not reach the words, so the mark has their meaning too.
        let hint = note.into_iter().chain([text::LIVE_HINT.to_string()]).collect::<Vec<_>>().join("\n");
        info(ui, theme, &words, &hint)
    })
}

/// The large figure of a card and what stands beside it: the unit, once where both have the same,
/// and the limit.
fn figure_words(used: Option<u64>, limit: Option<u64>) -> (String, String) {
    // i18n-exempt: figures and units, written the same in every language
    let limit = limit.map(|limit| format_bytes(Some(limit)));
    let Some(used) = used else {
        return ("—".to_owned(), limit.map_or_else(String::new, |limit| format!("/ {limit}")));
    };
    let used = format_bytes(Some(used));
    let (figure, unit) = used.split_once(' ').unwrap_or((&used, ""));
    let rest = match limit {
        Some(limit) if limit.ends_with(unit) => format!("/ {limit}"),
        Some(limit) => format!("{unit} / {limit}"),
        None => unit.to_owned(),
    };
    (figure.to_owned(), rest)
}

/// What ASTAROT uses, as the one large figure of a card, and the limit beside it, quieter.
fn show_figure(ui: &mut Ui<'_>, theme: &SegalTheme, data: &MemoryGraphData, size: f32) {
    let p = theme.palette;
    let used = data.actual_available.then_some(data.actual_app_total);
    let over = used.zip(data.limit).is_some_and(|(used, limit)| used > limit);
    ui.row().items_baseline().gap_x(theme.spacing.small).children(|ui| {
        let (figure, rest) = figure_words(used, data.limit);
        ui.text(figure)
            .mono()
            .text_size(size)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if over { p.state_warning } else { p.text });
        ui.text(rest).mono().text_size(theme.typography.subheading).text_color(p.description_text);
    });
}

/// Show the same warning once for the whole machine, regardless of the chart layout.
pub(crate) fn show_memory_warning(ui: &mut Ui<'_>, theme: &SegalTheme, snap: &ResourcesSnapshot) {
    if !matches!(standing(snap).0, ReadoutTone::Info | ReadoutTone::Active) {
        show_standing(ui, theme, snap);
    }
}

/// Keep measured usage and the node forecast distinct in a short row.
pub(crate) fn memory_summary(ui: &mut Ui<'_>, theme: &SegalTheme, data: &MemoryGraphData, ram_label: bool, forecast: bool) {
    ui.row().w_fill().flex_wrap().items_center().gap(theme.spacing.small).children(|ui| {
        if ram_label {
            ui.text(text::SECTION_RAM.to_string()).font_semibold().text_size(theme.typography.readout);
        }
        show_figure(ui, theme, data, theme.typography.readout);
        if forecast {
            ui.text(forecast_words(data, text::FORECAST_NODES.to_string())).text_size(theme.typography.description);
            if data.estimate_has_unmeasured {
                badge(ui, theme, &text::UNMEASURED_BADGE.to_string(), &text::UNMEASURED_HINT.to_string());
            }
        }
    });
}

/// The size of the figure of the memory a page is about, beside the headings around it.
fn large(theme: &SegalTheme) -> f32 {
    theme.typography.display * 1.4
}

/// The GPU memory: the figure, the bars and what they are made of.
fn show_vram(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, snap: &ResourcesSnapshot, preview: &mut Option<Feature>) {
    let data = build_memory_graph(snap, theme, Resource::Vram, *preview);
    let quiet = theme.palette.secondary_text;
    // The card's own width: a column as wide as its lines would only repeat what they took.
    let room = ui.available_width();
    segal_cpui::view!(ui, theme, {
        <row class="w-full flex-wrap items-start justify-between gap-sm">
            {
                segal_cpui::view!(ui, theme, {
                    <col>
                        {
                            if let Some(data) = &data {
                                show_figure(ui, theme, data, large(theme));
                            }
                            if let Some(gpu) = &snap.usage.gpu_name {
                                let width = (280.0 * factor(theme)).min(room);
                                ui.column().w(width).children(|ui| {
                                    segal_cpui::compact_text::identifier_label(ui, "gpu-name", gpu, Font::ui(theme.typography.description), quiet);
                                });
                            }
                        }
                    </col>
                });
                page.tab_stop(&show_standing(ui, theme, snap));
            }
        </row>
    });
    let Some(data) = data else {
        if let Some(info) = show_no_memory(ui, theme, snap) {
            page.tab_stop(&info);
        }
        return;
    };
    show_graph_notes(ui, theme, snap, &data);
    let ruler = Ruler::whole(&data, Resource::Vram);
    let bar = measured_part(ui, theme, snap, &data, &ruler);
    page.reveal_target(ui, rows::GRAPH, &bar);
    if snap.outlook.is_some() {
        show_forecast_line(ui, theme, page, &data, preview);
        estimated_bar(ui, theme, &data, &ruler, &forecast_words(&data, forecast_when(*preview)));
    }
}

/// Why there is no GPU memory to draw. Answers the "i" beside it, where there is more to say.
fn pending_meter(ui: &mut Ui<'_>, theme: &SegalTheme) {
    ui.column().w_fill().h(8. * factor(theme)).rounded(theme.radii.control).bg(theme.palette.border).children(|_| {});
}

fn show_no_memory(ui: &mut Ui<'_>, theme: &SegalTheme, snap: &ResourcesSnapshot) -> Option<cpui::Response> {
    let words = if snap.usage.state == UsageState::Measuring && snap.outlook.is_none() {
        pending_meter(ui, theme);
        return None;
    } else if snap.outlook.is_some_and(|o| o.machine.gpu.is_none()) && snap.usage.gpu_name.is_none() {
        return Some(quiet_line_with_hint(ui, theme, &text::NO_SEPARATE_GPU.to_string(), &text::NO_SEPARATE_GPU_HINT.to_string()));
    } else {
        text::GPU_UNKNOWN
    };
    quiet_line(ui, theme, &words.to_string());
    None
}

/// The main memory: the same bars, smaller.
fn show_ram(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, snap: &ResourcesSnapshot, preview: Option<Feature>) {
    let Some(data) = build_memory_graph(snap, theme, Resource::Ram, preview) else {
        let words = match snap.usage.state {
            UsageState::Unsupported => usage_text::state::UNSUPPORTED,
            UsageState::Failed => usage_text::state::FAILED,
            _ => return pending_meter(ui, theme),
        };
        quiet_line(ui, theme, &words.to_string());
        return;
    };
    segal_cpui::view!(ui, theme, {
        <row class="w-full flex-wrap items-center gap-sm">
            {
                show_figure(ui, theme, &data, theme.typography.heading);
                quiet_line(ui, theme, &text::SECTION_RAM.to_string());
                if data.reloading {
                    badge(ui, theme, &text::RELOADING_BADGE.to_string(), &text::RELOADING_HINT.to_string());
                }
            }
        </row>
    });
    show_graph_notes(ui, theme, snap, &data);
    let ruler = Ruler::whole(&data, Resource::Ram);
    let bar = measured_part(ui, theme, snap, &data, &ruler);
    page.tab_stop(&bar);
    if snap.outlook.is_some() {
        let words = forecast_words(&data, forecast_when(preview));
        let hint = forecast_hint();
        let mut tip = None;
        segal_cpui::view!(ui, theme, {
            <row class="w-full flex-wrap items-center gap-sm">
                {
                    ui.row().items_center().gap(theme.spacing.xsmall + 2.0).children(|ui| {
                        quiet_line(ui, theme, &words);
                        tip = Some(info(ui, theme, &words, &hint));
                    });
                    if data.estimate_has_unmeasured {
                        badge(ui, theme, &text::UNMEASURED_BADGE.to_string(), &text::UNMEASURED_HINT.to_string());
                    }
                }
            </row>
        });
        if let Some(tip) = tip {
            page.tab_stop(&tip);
        }
        estimated_bar(ui, theme, &data, &ruler, &words);
    }
}

/// The memory's card on the node graph's Resources screen. `data` holds the nodes of a workflow in
/// place of the features.
pub(crate) fn show_memory(ui: &mut Ui<'_>, theme: &SegalTheme, snap: &ResourcesSnapshot, data: Option<&MemoryGraphData>, resource: Resource) {
    segal_cpui::view!(ui, theme, {
        <row class="w-full flex-wrap items-center justify-between gap-sm">
            {
                if let Some(data) = data {
                    show_figure(ui, theme, data, large(theme));
                }
                show_memory_warning(ui, theme, snap);
            }
        </row>
    });
    let Some(data) = data else {
        if snap.usage.state == UsageState::Measuring && snap.outlook.is_none() {
            quiet_line(ui, theme, &usage_text::state::MEASURING.to_string());
        } else {
            show_no_memory(ui, theme, snap);
        }
        return;
    };
    show_graph_notes(ui, theme, snap, data);
    let ruler = Ruler::own(data, resource);
    measured_part(ui, theme, snap, data, &ruler);
    if snap.outlook.is_some() {
        let words = forecast_words(data, text::FORECAST_NODES.to_string());
        let over = data.limit.is_some_and(|line| data.forecast_total() > line);
        segal_cpui::view!(ui, theme, {
            <row class="w-full flex-wrap items-center gap-sm">
                {
                    let line = ui
                        .text(&words)
                        .text_size(theme.typography.readout)
                        .text_color(if over { theme.palette.state_failed } else { theme.palette.secondary_text })
                        .response();
                    let hint = forecast_hint();
                    segal_cpui::tooltip(ui, theme, &line, &hint);
                    info(ui, theme, &words, &hint);
                    if data.estimate_has_unmeasured {
                        badge(ui, theme, &text::UNMEASURED_BADGE.to_string(), &text::UNMEASURED_HINT.to_string());
                    }
                }
            </row>
        });
        estimated_bar(ui, theme, data, &ruler, &words);
    }
}

/// The measured bar, and under it the parts that are too narrow to hold their own names.
fn measured_part(ui: &mut Ui<'_>, theme: &SegalTheme, snap: &ResourcesSnapshot, data: &MemoryGraphData, ruler: &Ruler) -> cpui::Response {
    let names = names_inside(ui, theme, data, ruler);
    let bar = measured_bar(ui, theme, snap, data, ruler, &names);
    show_measured_legend(ui, theme, data, ruler, &names);
    bar
}

/// A few words on a tint, with what they mean as their hint.
fn badge(ui: &mut Ui<'_>, theme: &SegalTheme, words: &str, hint: &str) {
    let (_, shown) = ui
        .row()
        .bg(tint_over(theme.palette.warning_tint, theme.palette.surface))
        .rounded(theme.radii.small)
        .px(6.0)
        .py(2.0)
        .items_center()
        .children_with_response(|ui| {
            ui.text(words)
                .text_size(theme.typography.description)
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.palette.state_warning);
        });
    segal_cpui::tooltip(ui, theme, &shown, hint);
}

/// Why a bar is missing, or why no limit holds the memory.
fn show_graph_notes(ui: &mut Ui<'_>, theme: &SegalTheme, snap: &ResourcesSnapshot, data: &MemoryGraphData) {
    if data.limit.is_none() && snap.outlook.is_some() {
        segal_cpui::view!(ui, theme, {
            <status_readout tone={ReadoutTone::Warning} message={&text::NO_GATE_LIMIT.to_string()} />
        });
    }
    if data.capacity_changed {
        segal_cpui::view!(ui, theme, {
            <status_readout tone={ReadoutTone::Warning} message={&text::CAPACITY_CHANGED.to_string()} />
        });
    } else if !data.actual_available && snap.usage.state != UsageState::Measuring {
        segal_cpui::view!(ui, theme, {
            <status_readout tone={ReadoutTone::Warning} message={&text::ACTUAL_UNAVAILABLE_NOTE.to_string()} />
        });
    }
}

/// Which features the estimate is with, in words.
fn forecast_when(preview: Option<Feature>) -> String {
    match preview {
        Some(feature) => tr!(text::FORECAST_ONE, feature = feature.label().to_string()).to_string(),
        None => text::FORECAST_ALL.to_string(),
    }
}

/// What the lower bar adds up to, and by how much it passes the limit.
fn forecast_words(data: &MemoryGraphData, when: String) -> String {
    let amount = format_bytes(Some(data.forecast_total()));
    match data.limit.filter(|line| data.forecast_total() > *line) {
        Some(line) => {
            let over = format_bytes(Some(data.forecast_total() - line));
            tr!(text::FORECAST_OVER, when = when, amount = amount, over = over).to_string()
        }
        None => tr!(text::FORECAST, when = when, amount = amount).to_string(),
    }
}

/// That the lower bar is an estimate, and which.
fn forecast_hint() -> String {
    // i18n-exempt: only joins sentences that are translated apart
    format!("{}\n{}", text::FORECAST_NOTE, text::TRACK_ESTIMATE_HINT)
}

/// The words over the lower bar: what it stands for, and the way out of a preview.
fn show_forecast_line(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, data: &MemoryGraphData, preview: &mut Option<Feature>) {
    let height = ui.theme().control_height_sm + theme.spacing.small;
    // As high with its button as without, so that nothing below moves. The words stand on the bar
    // they are about.
    ui.row().w_fill().min_h(height).items_end().children(|ui| {
        segal_cpui::view!(ui, theme, {
            <row class="w-full flex-wrap items-center gap-sm">
                {
                    let words = forecast_words(data, forecast_when(*preview));
                    let over = data.limit.is_some_and(|line| data.forecast_total() > line);
                    let line = ui
                        .text(&words)
                        .text_size(theme.typography.readout)
                        .text_color(if over { theme.palette.state_failed } else { theme.palette.secondary_text })
                        .response();
                    let hint = forecast_hint();
                    segal_cpui::tooltip(ui, theme, &line, &hint);
                    page.tab_stop(&info(ui, theme, &words, &hint));
                    if data.estimate_has_unmeasured {
                        badge(ui, theme, &text::UNMEASURED_BADGE.to_string(), &text::UNMEASURED_HINT.to_string());
                    }
                    if preview.is_some() {
                        let clear = ui.button(text::PREVIEW_CLEAR.to_string()).ghost().small().response();
                        page.tab_stop(&clear);
                        if clear.clicked() {
                            *preview = None;
                        }
                    }
                }
            </row>
        });
    });
}

/// How long ago safe mode held a feature off. The core keeps the moment and not the hour.
fn ago(moment: Instant) -> String {
    let minutes = moment.elapsed().as_secs() / 60;
    match minutes {
        0 => graph_text::NOTICE_NOW.to_string(),
        1..60 => tr!(graph_text::NOTICE_MINUTES, count = minutes).to_string(),
        _ => tr!(graph_text::NOTICE_HOURS, count = minutes / 60).to_string(),
    }
}

/// The features safe mode holds off now and why. What would let one start is behind the "i" of its
/// row (decided on 2026-12-23).
fn show_holds(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, snap: &ResourcesSnapshot, action: &mut Option<ResourcesAction>) {
    if snap.held.is_empty() {
        return quiet_line(ui, theme, &text::HOLDS_NONE.to_string());
    }
    let active = active_feature_names(snap.outlook.as_ref());
    for held in &snap.held {
        let reason = hold_reason(held.resource, held.predicted_bytes, held.limit_bytes);
        let next = if active.is_empty() {
            text::HOLD_NEXT_ALONE.to_string()
        } else {
            tr!(text::HOLD_NEXT, features = active.join(&usage_text::SEPARATOR.to_string())).to_string()
        };
        list_row(ui, theme).children(|ui| {
            ui.icon(IconName::Warning).size(theme.typography.title).text_color(theme.palette.state_warning);
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-[2.0]">
                    {
                        segal_cpui::view!(ui, theme, {
                            <row class="w-full flex-wrap items-center gap-sm">
                                {
                                    ui.text(held.feature.label().to_string()).font_weight(FontWeight::SEMIBOLD);
                                    ui.text(tr!(text::HOLD_ADDS, amount = format_bytes(Some(held.adds_bytes))))
                                        .mono()
                                        .text_size(theme.typography.description)
                                        .text_color(theme.palette.state_warning);
                                }
                            </row>
                        });
                        let small = theme.typography.description;
                        let mark = line_with_hint(ui, theme, |ui| { ui.text(&reason).text_size(small); }, &reason, &next);
                        page.tab_stop(&mark);
                    }
                </col>
            });
            let open = ui.key(("hold-open", held.feature.id()), |ui| {
                text_link(ui, theme, &text::HOLD_OPEN_SETTINGS.to_string(), None)
            });
            page.tab_stop(&open);
            if open.clicked() {
                *action = Some(ResourcesAction::OpenPage(held.feature.page()));
            }
        });
    }
}

fn hold_reason(resource: Resource, predicted: u64, limit: u64) -> String {
    let (predicted, limit) = (format_bytes(Some(predicted)), format_bytes(Some(limit)));
    match resource {
        Resource::Vram => tr!(text::HOLD_REASON_VRAM, predicted = predicted, limit = limit).to_string(),
        Resource::Ram => tr!(text::HOLD_REASON_RAM, predicted = predicted, limit = limit).to_string(),
    }
}

/// What safe mode held off since the app started, the latest first: the core keeps eight. The
/// figures of the time are behind the "i" of the row (decided on 2026-12-23).
fn show_hold_history(ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, history: &[SafeModeHoldRecord]) {
    if history.is_empty() {
        return;
    }
    let heading = tr!(text::HISTORY, count = history.len()).to_string();
    segal_cpui::view!(ui, theme, {
        <col class="w-full pt-sm">
            {
                ui.text(&heading)
                    .aria_role(Role::Heading)
                    .aria_label(&heading)
                    .text_size(theme.typography.body)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.palette.text);
            }
        </col>
    });
    for record in history.iter().rev() {
        let feature = from_core_feature(record.feature).label().to_string();
        let reason = hold_reason(record.resource, record.predicted_bytes, record.limit_bytes);
        let left = tr!(text::HISTORY_RESERVE, reserve = record.deduction_gib).to_string();
        let measured = match record.measured_app_bytes {
            Some(app) => tr!(
                text::HISTORY_MEASURED,
                app = format_bytes(Some(app)),
                whole = format_bytes(record.measured_whole_bytes)
            )
            .to_string(),
            None => text::HISTORY_MEASURED_NONE.to_string(),
        };
        list_row(ui, theme).children(|ui| {
            ui.column().w((72.0 * factor(theme)).round()).children(|ui| quiet_line(ui, theme, &ago(record.recorded_at)));
            let item = tr!(text::HISTORY_ITEM, feature = feature).to_string();
            // i18n-exempt: only puts sentences that are translated apart on lines of their own
            let figures = format!("{reason}\n{left}\n{measured}");
            let mark = line_with_hint(ui, theme, |ui| { ui.text(&item); }, &item, &figures);
            page.tab_stop(&mark);
        });
    }
}

/// One line of the page's lists, as high as every other whatever it says.
fn list_row<'u, 'f>(ui: &'u mut Ui<'f>, theme: &SegalTheme) -> cpui::Container<'u, 'f> {
    ui.row()
        .w_fill()
        .min_h((LIST_ROW * factor(theme)).round())
        .py(theme.spacing.xsmall)
        .items_center()
        .gap(theme.spacing.small + theme.spacing.xsmall)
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
    /// Measured.
    Solid,
    /// Estimated, of a feature that is on.
    Estimated,
    /// Estimated, of a feature that is off.
    EstimatedOff,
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
    /// What the other apps hold. The bar draws it from its far end, where the limit leaves them
    /// room: the limit is on what this app holds, and beside its parts the others would seem to
    /// be past it.
    pub actual_others: Option<BarSegment>,
    pub estimate_total: u64,
    pub estimate_segments: Vec<BarSegment>,
    /// What the features that are off would add, without a preview.
    pub off_segments: Vec<BarSegment>,
    pub preview_segment: Option<BarSegment>,
    pub preview_over_limit: bool,
    pub estimate_has_unmeasured: bool,
    pub reloading: bool,
}

impl MemoryGraphData {
    /// The parts of the lower bar: the features that are on, then the one previewed or, without
    /// a preview, every other feature.
    fn forecast_segments(&self) -> Vec<BarSegment> {
        let rest = self.preview_segment.as_ref().map_or(self.off_segments.as_slice(), std::slice::from_ref);
        self.estimate_segments.iter().chain(rest).cloned().collect()
    }

    fn forecast_total(&self) -> u64 {
        self.forecast_segments().iter().fold(0, |total: u64, part| total.saturating_add(part.bytes))
    }
}

/// [`build_memory_graph`] with what the nodes of a workflow would take in place of the features.
pub(crate) fn graph_of_nodes(snap: &ResourcesSnapshot, theme: &SegalTheme, resource: Resource, nodes: Vec<BarSegment>, unmeasured: bool) -> Option<MemoryGraphData> {
    let mut data = build_memory_graph(snap, theme, resource, None)?;
    // What a stop left running holds memory whatever the nodes do.
    let left = text::PART_LEFT_RUNNING.to_string();
    data.estimate_segments.retain(|part| part.label == left);
    data.estimate_segments.splice(0..0, nodes);
    data.off_segments.clear();
    data.estimate_total = data.forecast_total();
    data.estimate_has_unmeasured = unmeasured;
    Some(data)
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
    let mut actual_others = None;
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
                actual_others = Some(BarSegment {
                    label: text::OTHER_APPS.to_string(),
                    bytes: others,
                    color: theme.palette.field_border,
                    style: SegmentStyle::Solid,
                });
            }
        }
    }

    let mut estimate_segments = Vec::new();
    let mut estimate_total = 0u64;
    let mut off_segments = Vec::new();
    let mut preview_segment = None;
    let mut preview_over_limit = false;
    let mut estimate_has_unmeasured = snap.plugins.active_nodes > 0;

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
                    style: SegmentStyle::Estimated,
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
                style: SegmentStyle::Estimated,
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
                        color: feature_color(theme, feature),
                        style: SegmentStyle::EstimatedOff,
                    });
                }
            }
        } else {
            for (idx, core_feature) in CoreFeature::ALL.into_iter().enumerate() {
                if outlook.on[idx] {
                    continue;
                }
                let recognition = !outlook.recognition_apart
                    && matches!(core_feature, CoreFeature::TranscriptionSend | CoreFeature::TranscriptionReceive);
                // Both kinds of recognition share one server, which counts once.
                if recognition && std::mem::replace(&mut recognition_counted, true) {
                    continue;
                }
                let bytes = bytes_of(budget.added(core_feature));
                if bytes > 0 {
                    let feature = from_core_feature(core_feature);
                    off_segments.push(BarSegment {
                        label: tr!(text::PREVIEW_SEGMENT, name = feature.label().to_string()).to_string(),
                        bytes,
                        color: feature_color(theme, feature),
                        style: SegmentStyle::EstimatedOff,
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
        actual_others,
        estimate_total,
        estimate_segments,
        off_segments,
        preview_segment,
        preview_over_limit,
        estimate_has_unmeasured,
        reloading: snap.translation_reloading && resource == Resource::Ram,
    })
}

/// How much memory the whole width of a card's bars stands for, and what is marked on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ruler {
    pub resource: Resource,
    pub end: u64,
    /// The limit, where it falls inside the bars.
    pub limit: Option<u64>,
    /// The bars reach past the limit, to the end of the memory: they show what the other apps hold
    /// and what the limit leaves them.
    whole: bool,
}

impl Ruler {
    /// The whole memory, where the limit can be moved.
    fn whole(data: &MemoryGraphData, resource: Resource) -> Self {
        Self { resource, end: data.size, limit: data.limit, whole: true }
    }

    /// What ASTAROT may hold, so that a full bar is a full budget. The whole memory once something
    /// passes the limit, which then has to be seen inside the bars.
    pub(crate) fn own(data: &MemoryGraphData, resource: Resource) -> Self {
        match data.limit {
            Some(limit) if limit > 0 && data.actual_app_total.max(data.forecast_total()) <= limit => {
                Self { resource, end: limit, limit: None, whole: false }
            }
            _ => Self::whole(data, resource),
        }
    }

    /// The ruler of the list of features: the GPU memory's, or the main memory's without a separate GPU.
    fn of(snap: &ResourcesSnapshot, theme: &SegalTheme) -> Option<Self> {
        [Resource::Vram, Resource::Ram].into_iter().find_map(|resource| {
            let data = build_memory_graph(snap, theme, resource, None)?;
            Some(Self::whole(&data, resource))
        })
    }

    pub(crate) fn of_load(&self, load: Load) -> u64 {
        match self.resource {
            Resource::Vram => load.vram,
            Resource::Ram => load.ram,
        }
    }

    /// How far `bytes` reach in a bar `width` wide.
    pub(crate) fn reach(&self, bytes: u64, width: f32) -> f32 {
        ((bytes as f64 / self.end as f64).clamp(0.0, 1.0) * f64::from(width)) as f32
    }
}

/// The heights of a memory's bars, at the UI scaling 100%.
struct BarHeights {
    tag: f32,
    actual: f32,
    forecast: f32,
    ticks: f32,
}

impl BarHeights {
    fn of(resource: Resource) -> Self {
        match resource {
            Resource::Vram => Self { tag: 20.0, actual: 34.0, forecast: 22.0, ticks: 20.0 },
            Resource::Ram => Self { tag: 18.0, actual: 14.0, forecast: 10.0, ticks: 18.0 },
        }
    }
}

/// How many GiB stand between two marks of the ruler, for a memory of `size` bytes: three to six
/// steps for most sizes.
fn tick_step(size: u64) -> u64 {
    // A card sold as 16 GiB reports a little less.
    let gib = size.div_ceil(1 << 30);
    [1, 2, 4, 8, 16, 32].into_iter().find(|step| gib / step <= 6).unwrap_or(64)
}

/// A figure of the ruler, from the left end of the bars.
#[derive(Debug, PartialEq)]
struct RulerMark {
    text: String,
    x: f32,
    width: f32,
}

/// The figures under bars `bar_w` wide: whole GiB from 0, the last one with the unit. Fewer of
/// them where they would come closer than `gap` to each other.
fn ruler_marks(size: u64, bar_w: f32, gap: f32, measure: impl Fn(&str) -> f32) -> Vec<RulerMark> {
    let mut step = tick_step(size);
    loop {
        // A memory a little short of a mark, as a card sold as 16 GiB is, ends at that mark.
        let last = ((size + size / 50) >> 30) / step;
        let marks: Vec<RulerMark> = (0..=last)
            .map(|index| {
                let gib = index * step;
                // i18n-exempt: figures and units, written the same in every language
                let text = if index == last { format!("{gib} GiB") } else { gib.to_string() };
                let width = measure(&text);
                let center = (((gib << 30) as f64 / size as f64).min(1.0) * f64::from(bar_w)) as f32;
                RulerMark { x: (center - width * 0.5).clamp(0.0, (bar_w - width).max(0.0)), text, width }
            })
            .collect();
        if last <= 1 || marks.windows(2).all(|pair| pair[0].x + pair[0].width + gap <= pair[1].x) {
            return marks;
        }
        step *= 2;
    }
}

/// The name and the amount of each measured part, where its part of the bar is wide enough to hold
/// them.
fn names_inside(ui: &mut Ui<'_>, theme: &SegalTheme, data: &MemoryGraphData, ruler: &Ruler) -> Vec<Option<String>> {
    let (width, font) = (ui.available_width(), name_font(theme));
    let high = BarHeights::of(ruler.resource).actual >= 24.0;
    data.actual_segments
        .iter()
        .map(|part| {
            let words = format!("{}  {}", part.label, format_bytes(Some(part.bytes)));
            let room = ruler.reach(part.bytes, width) - 24.0 * factor(theme);
            (high && ui.font_system().measure(font, &words) <= room).then_some(words)
        })
        .collect()
}

fn name_font(theme: &SegalTheme) -> Font {
    Font::ui(theme.typography.description).weight(FontWeight::SEMIBOLD)
}

/// What is measured now, over the ruler that both bars share.
fn measured_bar(ui: &mut Ui<'_>, theme: &SegalTheme, snap: &ResourcesSnapshot, data: &MemoryGraphData, ruler: &Ruler, names: &[Option<String>]) -> cpui::Response {
    let memory = match ruler.resource {
        Resource::Vram => usage_text::memory::VRAM.to_string(),
        Resource::Ram => usage_text::memory::RAM.to_string(),
    };
    let said = tr!(
        text::BAR_ARIA,
        memory = memory,
        actual = format_bytes(data.actual_available.then_some(data.actual_app_total)),
        estimate = format_bytes(snap.outlook.map(|_| data.estimate_total)),
        limit = format_bytes(data.limit),
        total = format_bytes(Some(data.size))
    )
    .to_string();
    let limit_tag = tr!(text::BAR_LIMIT, limit = format_bytes(data.limit)).to_string();
    let p = theme.palette;
    let scale = factor(theme);
    let heights = BarHeights::of(ruler.resource);
    let top = if ruler.limit.is_some() { (heights.tag * scale).round() } else { 0.0 };
    let (bar_h, ticks_h) = ((heights.actual * scale).round(), (heights.ticks * scale).round());
    let mark_font = Font::mono(theme.typography.description);
    let name_font = name_font(theme);
    let radius = bar_radius(theme, bar_h);

    let pointer = ui.pointer();
    let mut hover_tip: Option<String> = None;
    let bar = ui
        .canvas(Sizing::FILL, top + bar_h + ticks_h)
        .focusable()
        .track_pointer()
        .aria_role(Role::Meter)
        .aria_label(&said)
        .aria_description(text::TRACK_ACTUAL_HINT.to_string())
        .paint(|painter| {
            let (w, _) = painter.size();
            let limit_x = ruler.limit.map(|line| ruler.reach(line, w));
            painter.rounded(Rect::new(0.0, top, w, bar_h), radius, p.track);
            // What the limit leaves to VRChat and the other apps.
            if let Some(x) = limit_x.filter(|x| w - x > 1.0) {
                draw_hatch(painter, Rect::new(x, top, w - x, bar_h), 8.0, p.secondary_text.alpha(0.22));
            }
            if data.actual_available {
                if let Some(others) = data.actual_others.as_ref().filter(|_| ruler.whole) {
                    let part = ruler.reach(others.bytes, w).max(2.0);
                    painter.rounded(Rect::new(w - part, top, part, bar_h), radius, others.color);
                }
                let mut x = 0.0;
                for (part, name) in data.actual_segments.iter().zip(names) {
                    let end = draw_part(painter, (x, top, w, bar_h), ruler.reach(part.bytes, w), radius, part);
                    if let Some(name) = name {
                        let ink = if part.color == p.primary { p.on_primary } else { p.on_success };
                        painter.text(name_font, ((x + 12.0 * scale).round(), top + ((bar_h - name_font.size * 1.35) * 0.5).round()), name, ink);
                    }
                    x = end;
                }
            } else {
                // No reading: an empty outline, never a bar of nothing.
                dashed_outline(painter, Rect::new(1.0, top + 1.0, w - 2.0, bar_h - 2.0), 1.0, p.field_border.alpha(0.6));
            }
            if let Some(x) = limit_x {
                let over = data.preview_over_limit || data.limit.is_some_and(|line| data.actual_available && data.actual_app_total > line);
                let color = if over { p.state_warning } else { p.text };
                painter.line((x, top - 3.0), (x, top + bar_h + 3.0), 2.0, color);
                let tag_w = painter.measure(mark_font, &limit_tag);
                painter.text(mark_font, ((x - tag_w * 0.5).clamp(0.0, (w - tag_w).max(0.0)).round(), 0.0), &limit_tag, color);
            }
            for mark in ruler_marks(ruler.end, w, 6.0 * scale, |text| painter.measure(mark_font, text)) {
                painter.text(mark_font, (mark.x.round(), top + bar_h + 4.0), &mark.text, p.description_text);
            }

            // The part under the pointer says its name and amount.
            if let Some(x) = under_pointer(painter, pointer, top, bar_h).filter(|_| data.actual_available) {
                let free = data.actual_whole_used.map(|whole| data.size.saturating_sub(whole));
                hover_tip = hit_test_segment(x, w, ruler, &data.actual_segments, data.size)
                    .or_else(|| {
                        let others = data.actual_others.as_ref().filter(|others| ruler.whole && x >= w - ruler.reach(others.bytes, w).max(2.0))?;
                        Some(segment_words(&others.label, others.bytes, data.size))
                    })
                    .or_else(|| free.map(|free| segment_words(&text::FREE_MEMORY.to_string(), free, data.size)));
            }
        });
    segal_cpui::tooltip(ui, theme, &bar, hover_tip.as_ref().unwrap_or(&said));
    bar
}

/// What everything would take, on the ruler of the bar above it: hatched, as it is not measured.
fn estimated_bar(ui: &mut Ui<'_>, theme: &SegalTheme, data: &MemoryGraphData, ruler: &Ruler, words: &str) {
    let p = theme.palette;
    let height = (BarHeights::of(ruler.resource).forecast * factor(theme)).round();
    let radius = bar_radius(theme, height);
    let parts = data.forecast_segments();
    let pointer = ui.pointer();
    let mut hover_tip: Option<String> = None;
    let bar = ui.canvas(Sizing::FILL, height).track_pointer().aria_role(Role::Meter).aria_label(words).paint(|painter| {
        let (w, h) = painter.size();
        painter.rounded(Rect::new(0.0, 0.0, w, h), radius, p.track);
        let mut x = 0.0;
        for part in &parts {
            x = draw_part(painter, (x, 0.0, w, h), ruler.reach(part.bytes, w), radius, part);
        }
        if let Some(line) = ruler.limit.map(|line| ruler.reach(line, w)) {
            if x - line > 0.5 {
                // The part past the limit: what safe mode would not let start.
                let over = Rect::new(line, 0.0, x - line, h);
                painter.rect(over, p.surface);
                painter.rect(over, p.state_failed.alpha(0.42));
                draw_hatch(painter, over, 6.0, p.state_failed);
            }
            painter.line((line, 0.0), (line, h), 2.0, if x - line > 0.5 { p.state_warning } else { p.text });
        }
        hover_tip = under_pointer(painter, pointer, 0.0, h).and_then(|x| hit_test_segment(x, w, ruler, &parts, data.size));
    });
    segal_cpui::tooltip(ui, theme, &bar, hover_tip.as_deref().unwrap_or(words));
}

/// Where the pointer is along a bar at `top` of its canvas, while it is over it.
fn under_pointer(painter: &cpui::Painter<'_>, pointer: Option<(f32, f32)>, top: f32, height: f32) -> Option<f32> {
    let (x, y) = pointer.filter(|_| painter.response().hovered())?;
    let rect = painter.response().rect();
    (top..=top + height).contains(&(y - rect.y)).then_some(x - rect.x)
}

fn bar_radius(theme: &SegalTheme, height: f32) -> f32 {
    (theme.radii.small * 1.5).min(height * 0.5)
}

/// One part of a bar from `x` on, a little apart from the next. Answers where that one starts.
fn draw_part(p: &mut cpui::Painter<'_>, (x, y, bar_w, height): (f32, f32, f32, f32), wide: f32, radius: f32, part: &BarSegment) -> f32 {
    let room = (bar_w - x).max(0.0);
    if room <= 0.5 || wide <= 0.0 {
        return x;
    }
    // A part too small to see is still there.
    let wide = wide.max(4.0).min(room);
    let rect = Rect::new(x, y, (wide - 2.0).max(1.0), height);
    match part.style {
        SegmentStyle::Solid => p.rounded(rect, radius, part.color),
        SegmentStyle::Estimated => {
            p.rounded(rect, radius, part.color.alpha(0.34));
            draw_hatch(p, rect, 7.0, part.color.alpha(0.9));
        }
        SegmentStyle::EstimatedOff => {
            p.rounded(rect, radius, part.color.alpha(0.16));
            draw_hatch(p, rect, 7.0, part.color.alpha(0.62));
        }
    }
    x + wide
}

fn dashed_outline(painter: &mut cpui::Painter<'_>, frame: Rect, width: f32, color: Color) {
    let mut path = Path::new();
    path.move_to(frame.x, frame.y)
        .line_to(frame.x + frame.w, frame.y)
        .line_to(frame.x + frame.w, frame.y + frame.h)
        .line_to(frame.x, frame.y + frame.h)
        .close();
    painter.stroke_path(&path, StrokeStyle::new(width).cap(LineCap::Butt).dash(&[4.0, 3.0], 0.0), color);
}

fn draw_segment(p: &mut cpui::Painter<'_>, rect: Rect, style: SegmentStyle, color: Color) {
    match style {
        SegmentStyle::Solid => p.rect(rect, color),
        SegmentStyle::Estimated => {
            p.rect(rect, color.alpha(0.42));
            draw_hatch(p, rect, 6.0, color);
        }
        SegmentStyle::EstimatedOff => {
            p.rect(rect, color.alpha(0.14));
            draw_hatch(p, rect, 6.0, color.alpha(0.55));
        }
    }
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

fn segment_words(label: &str, bytes: u64, total: u64) -> String {
    let percent = ((bytes as f64 / total as f64) * 100.0).round() as u64;
    tr!(
        text::SEGMENT_TOOLTIP,
        label = label,
        amount = format_bytes(Some(bytes)),
        percent = percent,
        total = format_bytes(Some(total))
    )
    .to_string()
}

fn hit_test_segment(at: f32, bar_w: f32, ruler: &Ruler, segments: &[BarSegment], total: u64) -> Option<String> {
    let mut x = 0.0f32;
    for part in segments {
        let wide = ruler.reach(part.bytes, bar_w).max(4.0).min((bar_w - x).max(0.0));
        if (x..=x + wide).contains(&at) {
            return Some(segment_words(&part.label, part.bytes, total));
        }
        x += wide;
    }
    None
}

/// What the measured bar does not name itself, in its order: a swatch, a name and an amount each.
fn show_measured_legend(ui: &mut Ui<'_>, theme: &SegalTheme, data: &MemoryGraphData, ruler: &Ruler, names: &[Option<String>]) {
    ui.row()
        .w_fill()
        // A part that grows into its place in the bar leaves no gap here to close.
        .min_h((theme.typography.description * 1.35).round())
        .flex_wrap()
        .items_center()
        .gap_x(theme.spacing.medium)
        .gap_y(theme.spacing.xsmall)
        .children(|ui| {
            for (seg, _) in data.actual_segments.iter().zip(names).filter(|(_, name)| name.is_none()) {
                let hint = (seg.label == text::PART_OTHER.to_string()).then(|| text::PART_OTHER_HINT.to_string());
                legend_item(ui, theme, Swatch::Part(seg.color), &seg.label, seg.bytes, hint.as_deref());
            }
            if !ruler.whole {
                return;
            }
            if let Some(whole) = data.actual_whole_used.filter(|_| data.actual_available) {
                let free = data.size.saturating_sub(whole);
                legend_item(ui, theme, Swatch::Part(theme.palette.track), &text::FREE_MEMORY.to_string(), free, None);
            }
            if let Some(others) = &data.actual_others {
                legend_item(ui, theme, Swatch::Part(others.color), &others.label, others.bytes, None);
            }
            if data.limit.is_some() {
                let hint = tr!(text::BAR_SCALE_HINT, reserve = format_bytes(Some(data.reserve))).to_string();
                legend_item(ui, theme, Swatch::Reserve, &text::RESERVED_ZONE.to_string(), data.reserve, Some(&hint));
            }
        });
}

#[derive(Clone, Copy)]
enum Swatch {
    Part(Color),
    /// The memory the limit leaves to the other apps.
    Reserve,
}

fn legend_item(ui: &mut Ui<'_>, theme: &SegalTheme, swatch: Swatch, label: &str, bytes: u64, hint: Option<&str>) {
    let small = theme.typography.description;
    let p = theme.palette;
    let (_, item) = ui.row().items_center().gap(theme.spacing.xsmall + 2.0).children_with_response(|ui| {
        let side = (10.0 * factor(theme)).round();
        ui.canvas(side, side).paint(|painter| {
            let square = Rect::new(0.0, 0.0, side, side);
            match swatch {
                Swatch::Part(color) => painter.rounded(square, 2.0, color),
                Swatch::Reserve => {
                    painter.rounded(square, 2.0, p.track);
                    draw_hatch(painter, square, 4.0, p.secondary_text.alpha(0.7));
                }
            }
        });
        ui.text(label).text_size(small).text_color(p.secondary_text);
        ui.text(format_bytes(Some(bytes))).mono().text_size(small).text_color(p.text);
    });
    if let Some(tip) = hint {
        segal_cpui::tooltip(ui, theme, &item, tip);
    }
}

/// What each feature is estimated to take: one line each, with a bar on the ruler above.
fn show_feature_breakdown(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    page: &mut PageUi<'_>,
    snap: &ResourcesSnapshot,
    preview: &mut Option<Feature>,
    action: &mut Option<ResourcesAction>,
) {
    let Some(outlook) = snap.outlook else {
        return pending_meter(ui, theme);
    };
    if !outlook.on.iter().any(|&on| on) {
        quiet_line(ui, theme, &text::NO_ACTIVE_FEATURES.to_string());
    }
    let ruler = Ruler::of(snap, theme);
    for feature in Feature::ALL {
        feature_row(ui, theme, page, snap, &outlook, ruler.as_ref(), feature, preview, action);
    }
}

#[allow(clippy::too_many_arguments)]
fn feature_row(
    ui: &mut Ui<'_>,
    theme: &SegalTheme,
    page: &mut PageUi<'_>,
    snap: &ResourcesSnapshot,
    outlook: &Outlook,
    ruler: Option<&Ruler>,
    feature: Feature,
    preview: &mut Option<Feature>,
    action: &mut Option<ResourcesAction>,
) {
    let small = theme.typography.description;
    let p = theme.palette;
    let idx = feature_index(feature);
    let on = outlook.on[idx];
    let pred = outlook.predictions[idx];
    let adds = outlook.budget().added(to_core_feature(feature));
    let held = snap.held.iter().any(|h| h.feature == feature);
    let shared = !on && adds == Load::default() && pred.load != Load::default();
    let load = if on { pred.load } else { adds };
    let can_preview = !on && (adds.vram > 0 || adds.ram > 0);
    let (state, state_color) = if on {
        (text::STATE_ON, p.state_active)
    } else if held {
        (text::STATE_HELD, p.state_warning)
    } else if shared {
        (text::STATE_SHARED, p.secondary_text)
    } else if !pred.measured {
        (text::STATE_UNMEASURED, p.secondary_text)
    } else {
        (text::STATE_OFF, p.secondary_text)
    };
    let state = state.to_string();
    let amount = |bytes: u64| {
        if !pred.measured && bytes == 0 && !shared { text::STATE_UNMEASURED.to_string() } else { format_bytes(Some(bytes)) }
    };
    let (vram, ram) = (amount(load.vram), amount(load.ram));
    let cpu = cpu_level_words(pred.cpu);
    let model = snap.model_labels[idx].clone().unwrap_or_else(|| text::MODEL_UNSET.to_string());
    let selected = *preview == Some(feature);
    let color = feature_color(theme, feature);
    let style = if on { SegmentStyle::Estimated } else { SegmentStyle::EstimatedOff };
    let said = tr!(
        text::FEATURE_ROW_ARIA,
        feature = feature.label().to_string(),
        state = state.clone(),
        vram = vram.clone(),
        ram = ram.clone(),
        cpu = cpu.clone()
    )
    .to_string();
    // The bar's memory stands beside it, and the other one under it with the processor.
    let (main, rest) = match ruler.map(|ruler| ruler.resource) {
        Some(Resource::Ram) => (format!("{} {ram}", usage_text::short::RAM), format!("{} {vram}", usage_text::short::VRAM)),
        _ => (format!("{} {vram}", usage_text::short::VRAM), format!("{} {ram}", usage_text::short::RAM)),
    };
    let rest = [rest, tr!(forecast_text::CPU, level = cpu).to_string()].join("   ");

    let scale = factor(theme);
    let head = |ui: &mut Ui<'_>| {
        segal_cpui::view!(ui, theme, {
            <row class="w-full items-center gap-sm">
                {
                    let side = (10.0 * scale).round();
                    ui.canvas(side, side).paint(|painter| {
                        let square = Rect::new(0.0, 0.0, side, side);
                        painter.rounded(square, 2.0, color);
                        if !on {
                            painter.rounded(Rect::new(1.5, 1.5, side - 3.0, side - 3.0), 1.0, p.surface);
                        }
                    });
                    segal_cpui::view!(ui, theme, {
                        <col class="w-full">
                            {
                                ui.text(feature.label().to_string()).font_weight(FontWeight::MEDIUM).truncate();
                                segal_cpui::compact_text::identifier_label(ui, feature.id(), &model, Font::ui(small), p.description_text);
                            }
                        </col>
                    });
                }
            </row>
        });
    };
    let bar = |ui: &mut Ui<'_>| {
        segal_cpui::view!(ui, theme, {
            <col class="w-full gap-xs">
                {
                    if let Some(ruler) = ruler {
                        ui.canvas(Sizing::FILL, (10.0 * scale).round()).paint(|painter| {
                            let (w, h) = painter.size();
                            let at = |bytes: u64| ruler.reach(bytes, w);
                            painter.rounded(Rect::new(0.0, 0.0, w, h), theme.radii.small, p.track);
                            let own = ruler.of_load(load);
                            if own > 0 {
                                draw_segment(painter, Rect::new(0.0, 0.0, at(own).max(2.0), h), style, color);
                            }
                            if let Some(limit) = ruler.limit {
                                painter.line((at(limit), 0.0), (at(limit), h), 2.0, p.secondary_text);
                            }
                        });
                    }
                    ui.text(&rest).text_size(small).text_color(p.secondary_text).truncate();
                }
            </col>
        });
    };
    let figures = |ui: &mut Ui<'_>| {
        ui.column().w((112.0 * scale).round()).items_end().children(|ui| {
            ui.text(&main).mono().text_size(small);
            ui.text(&state).text_size(small).font_weight(FontWeight::SEMIBOLD).text_color(state_color);
        });
    };
    let mut button = |ui: &mut Ui<'_>| {
        // Its words end where the other rows' controls do.
        ui.column().w((132.0 * scale).round()).mr(-theme.spacing.small).items_end().children(|ui| {
            if can_preview {
                let mut pressed = selected;
                let words = if selected { text::HOLD_PREVIEW_ON } else { text::HOLD_PREVIEW_OFF };
                // As plain to read as the other rows' buttons, also while it is not pressed.
                let base = ui.theme();
                let plain = Theme { muted_foreground: base.foreground, ..base };
                let toggle = ui.key(("feature-preview", feature.id()), |ui| {
                    ui.with_theme(plain, |ui| ui.toggle(&mut pressed, words.to_string()).small().aria_label(&said).response())
                });
                segal_cpui::tooltip(ui, theme, &toggle, text::PREVIEW_HINT.to_string());
                page.tab_stop(&toggle);
                if toggle.clicked() {
                    *preview = pressed.then_some(feature);
                }
            } else {
                let open = ui.key(("feature-open", feature.id()), |ui| {
                    ui.button(text::HOLD_OPEN_SETTINGS.to_string()).ghost().small().aria_label(&said).response()
                });
                page.tab_stop(&open);
                if open.clicked() {
                    *action = Some(ResourcesAction::OpenPage(feature.page()));
                }
            }
        });
    };
    // Under this the bar is too short for the words under it.
    if ui.available_width() >= 476.0 * scale {
        ui.row().w_fill().min_h(42. * scale).items_center().gap(theme.spacing.xsmall).children(|ui| {
            ui.column().w((148.0 * scale).round()).children(head);
            bar(ui);
            figures(ui);
            button(ui);
        });
    } else {
        segal_cpui::view!(ui, theme, {
            <col class="w-full py-sm gap-xs">
                <row class="w-full items-center gap-sm">
                    {
                        head(ui);
                        figures(ui);
                    }
                </row>
                <row class="w-full items-center gap-sm">
                    {
                        bar(ui);
                        button(ui);
                    }
                </row>
            </col>
        });
    }
}

/// The processor: ASTAROT's share of it.
fn show_cpu(ui: &mut Ui<'_>, theme: &SegalTheme, snap: &ResourcesSnapshot) {
    let p = theme.palette;
    let Some(cpu) = snap.usage.cpu else {
        return quiet_line(ui, theme, &text::CPU_WAITING.to_string());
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
    segal_cpui::view!(ui, theme, {
        <row class="w-full flex-wrap items-center justify-between gap-sm">
            {
                // i18n-exempt: a figure
                segal_cpui::view!(ui, theme, {
                    <row class="items-center gap-sm">
                        {
                            segal_cpui::view!(ui, theme, {
                                <text class="font-mono text-subheading font-semibold">{format!("{total:.1}%")}</text>
                            });
                            quiet_line(ui, theme, &text::CPU_USED.to_string());
                        }
                    </row>
                });
                quiet_line(ui, theme, &detail);
            }
        </row>
    });
    ui.canvas(Sizing::FILL, 8.0).aria_role(Role::Meter).aria_label(&summary).paint(|painter| {
        let (w, h) = painter.size();
        painter.rounded(Rect::new(0.0, 0.0, w, h), theme.radii.small, p.track);
        let mut x = 0.0f32;
        for (percent, color) in [(cpu.speech, p.primary), (cpu.conversion, p.speaker_b), (cpu.other, p.speaker_c)] {
            let part = ((percent / 100.0).clamp(0.0, 1.0) as f32) * w;
            if part > 0.5 {
                painter.rect(Rect::new(x, 0.0, part.min((w - x).max(0.0)), h), color);
                x += part;
            }
        }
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

pub(crate) fn feature_index(feature: Feature) -> usize {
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
    fn a_figure_below_a_gibibyte_is_in_mebibytes_and_names_a_unit_once() {
        for (used, limit, figure, rest) in [
            (Some(42 * MIB), None, "42", "MiB"),
            (Some(42 * MIB), Some(12 * GIB), "42", "MiB / 12.0 GiB"),
            (Some(42 * MIB), Some(512 * MIB), "42", "/ 512 MiB"),
            (Some(3 * GIB / 2), Some(12 * GIB), "1.5", "/ 12.0 GiB"),
            (Some(GIB), None, "1.0", "GiB"),
            (Some(0), None, "0", "MiB"),
            (None, Some(12 * GIB), "—", "/ 12.0 GiB"),
            (None, None, "—", ""),
        ] {
            assert_eq!(figure_words(used, limit), (figure.to_owned(), rest.to_owned()), "{used:?} of {limit:?}");
        }
    }

    #[test]
    fn the_ruler_keeps_its_figures_apart_in_a_narrow_card() {
        // As wide as the figures are in the pictures: about 7 px a character.
        let measure = |text: &str| 7.0 * text.len() as f32;
        let texts = |size, width| {
            let marks = ruler_marks(size, width, 6.0, measure);
            assert!(marks.windows(2).all(|pair| pair[0].x + pair[0].width + 6.0 <= pair[1].x), "{size} {width}: {marks:?}");
            assert!(marks.iter().all(|mark| mark.x >= 0.0 && mark.x + mark.width <= width), "{size} {width}: {marks:?}");
            marks.into_iter().map(|mark| mark.text).collect::<Vec<_>>()
        };
        // A card sold as 16 GiB reports a little less.
        let card = 16 * GIB - 300 * MIB;
        assert_eq!(texts(card, 600.0), ["0", "4", "8", "12", "16 GiB"]);
        assert_eq!(texts(card, 290.0), ["0", "4", "8", "12", "16 GiB"]);
        for gib in [2, 4, 6, 8, 10, 12, 24, 32, 48, 62, 128] {
            for width in [120.0, 200.0, 290.0, 400.0, 800.0] {
                assert!(texts(gib * GIB, width).last().unwrap().ends_with(" GiB"), "{gib} {width}");
            }
        }
    }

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
            kinds: [None; 6],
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
            plugins: Default::default(),
        };

        let vram = build_memory_graph(&snap, &theme, Resource::Vram, Some(Feature::Rvc)).unwrap();
        assert_eq!(vram.size, 8 * GIB);
        assert_eq!(vram.limit, Some(4 * GIB));
        assert_eq!(vram.reserve, 4 * GIB);
        assert_eq!(vram.actual_app_total, 3 * GIB + 128 * MIB);
        // The app's own parts are what stands beside the limit; the others have their own end.
        let own: u64 = vram.actual_segments.iter().map(|part| part.bytes).sum();
        assert_eq!(own, vram.actual_app_total);
        assert_eq!(vram.actual_others.as_ref().map(|others| others.bytes), Some(5 * GIB - vram.actual_app_total));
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

    /// What pointing `x` px into an 800 px bar for the first 8 of 16 GiB says of `segments`.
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
        let ruler = Ruler { resource: Resource::Vram, end: 8 * GIB, limit: None, whole: false };
        hit_test_segment(x, 800.0, &ruler, &segments, 16 * GIB)
    }

    #[test]
    fn pointing_at_a_bar_names_the_segment_there_with_its_amount_and_share() {
        let _lang = astarot_i18n::testing::use_language("en");
        // 200, 100 and 50 px, and nothing after them.
        let bar = [("Speech", 2 * GIB), ("App", GIB), ("Other", 512 * MIB)];
        for (from, to, said) in [
            (1.0, 199.0, Some("Speech: 2.0 GiB (13% of 16.0 GiB)")),
            (201.0, 299.0, Some("App: 1.0 GiB (6% of 16.0 GiB)")),
            (301.0, 349.0, Some("Other: 512 MiB (3% of 16.0 GiB)")),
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
        // 1 MiB is a tenth of a pixel. It takes up 4 px, and the next one starts after it.
        let thin = [("Thin", MIB), ("App", GIB)];
        for (x, said) in [
            (3.5, Some("Thin: 1 MiB (0% of 16.0 GiB)")),
            (4.5, Some("App: 1.0 GiB (6% of 16.0 GiB)")),
            (103.5, Some("App: 1.0 GiB (6% of 16.0 GiB)")),
            (104.5, None),
        ] {
            assert_eq!(pointed_at(x, &thin).as_deref(), said, "{x} px");
        }
        // An estimate can add up to more than the bar holds. The words keep the full amount.
        let over = [("Speech", 6 * GIB), ("App", 4 * GIB)];
        for (x, said) in [
            (599.0, Some("Speech: 6.0 GiB (38% of 16.0 GiB)")),
            (601.0, Some("App: 4.0 GiB (25% of 16.0 GiB)")),
            (799.0, Some("App: 4.0 GiB (25% of 16.0 GiB)")),
            (803.0, None),
        ] {
            assert_eq!(pointed_at(x, &over).as_deref(), said, "{x} px");
        }
    }

    #[test]
    fn a_full_bar_is_a_full_budget_until_something_passes_the_limit() {
        let theme = SegalTheme::default();
        let load = |vram| Prediction { load: Load { vram, ram: 0 }, measured: true, cpu: CpuLoad::Light };
        let mut snap = ResourcesSnapshot {
            usage: UsageReading {
                state: UsageState::Ready,
                vram: Some(MeasuredMemory { app: AppUsage { speech: GIB, conversion: 0, other: 0 }, size: Some(12 * GIB), used: Some(6 * GIB), line: None }),
                ..Default::default()
            },
            outlook: Some(Outlook {
                machine: Machine { gpu: Some(12 * GIB), ram: Some(32 * GIB) },
                vram_limit: None,
                ram_limit: None,
                predictions: [load(GIB); 6],
                kinds: [None; 6],
                on: [false; 6],
                recognition_apart: true,
                left_running: Load::default(),
                after_stop: Load::default(),
            }),
            deduction_gib: 4,
            ..Default::default()
        };
        let ruler = |snap: &ResourcesSnapshot, bytes| {
            let node = BarSegment { label: "node".into(), bytes, color: theme.palette.primary, style: SegmentStyle::EstimatedOff };
            let data = graph_of_nodes(snap, &theme, Resource::Vram, vec![node], false).unwrap();
            assert_eq!(data.forecast_total(), bytes, "the nodes stand in for every feature");
            let ruler = Ruler::own(&data, Resource::Vram);
            (ruler.end / GIB, ruler.limit.map(|line| line / GIB))
        };
        assert_eq!(ruler(&snap, 8 * GIB), (8, None));
        assert_eq!(ruler(&snap, 9 * GIB), (12, Some(8)), "the estimate passes the limit");
        snap.usage.vram.as_mut().unwrap().app.speech = 9 * GIB;
        assert_eq!(ruler(&snap, GIB), (12, Some(8)), "the use passes the limit");
        snap.usage.vram.as_mut().unwrap().app.speech = GIB;
        snap.deduction_gib = 64;
        assert_eq!(ruler(&snap, GIB), (12, Some(0)), "nothing is left to fill");
        let data = build_memory_graph(&snap, &theme, Resource::Vram, None).unwrap();
        assert_eq!(Ruler::whole(&data, Resource::Vram).end, 12 * GIB);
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

    #[test]
    fn memory_graph_marks_estimate_unmeasured_when_active_plugins_exist() {
        let theme = SegalTheme::lilac();
        let measured_pred = Prediction {
            load: Load { vram: GIB, ram: GIB },
            measured: true,
            ..Default::default()
        };
        let mut snap = ResourcesSnapshot {
            outlook: Some(Outlook {
                machine: Machine { gpu: Some(12 * GIB), ram: Some(32 * GIB) },
                vram_limit: Some(8 * GIB),
                ram_limit: Some(28 * GIB),
                predictions: [measured_pred; 6],
                kinds: [None; 6],
                on: [true, false, false, false, false, false],
                recognition_apart: true,
                left_running: Load::default(),
                after_stop: Load::default(),
            }),
            ..Default::default()
        };
        for resource in [Resource::Vram, Resource::Ram] {
            let graph = build_memory_graph(&snap, &theme, resource, None).unwrap();
            assert!(!graph.estimate_has_unmeasured);
        }
        snap.plugins.active_nodes = 1;
        for resource in [Resource::Vram, Resource::Ram] {
            let graph = build_memory_graph(&snap, &theme, resource, None).unwrap();
            assert!(graph.estimate_has_unmeasured);
        }
    }
}
