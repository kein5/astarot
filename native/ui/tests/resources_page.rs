//! Headless tests (and optional screenshot capture) for the Resources & safe-mode budget page.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use astarot_core::config::secrets::MemoryStore;
use astarot_core::config::{
    Config, Environment as CoreEnvironment, Platform as CorePlatform, keys,
};
use astarot_core::controller::readiness::Feature as CoreFeature;
use astarot_core::controller::resource_budget::{
    Budget, CpuLoad, Load, Machine, Outlook, Prediction, Resource, SafeModeHoldRecord,
};
use astarot_core::gpu_memory::AppUsage;
use astarot_core::process_usage::CpuShare;
use astarot_platform::{QueuedDialogs, RecordingUrlOpener};
use astarot_ui::advanced_page::AdvancedPage;
use astarot_ui::feature_switches::Feature;
use astarot_ui::resources_page::{
    HeldFeature, MeasuredMemory, ResourcesAction, ResourcesPage, ResourcesSnapshot, UsageLevel,
    UsageReading, UsageState,
};
use astarot_ui::settings_frame::{FrameContext, PageId, PageUi, SettingsFrame};
use cpui::accesskit::{Node, NodeId, Role};
use cpui::{App, Color, Context, Offscreen, Rect, Ui};
use segal_cpui::{FontConfig, FontStrategy, SegalTheme};

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

fn open_config(dir: &Path) -> Arc<Config> {
    let env = CoreEnvironment {
        version: "0.10.0-test".to_string(),
        state_dir: dir.to_path_buf(),
        app_dir: dir.to_path_buf(),
        data_dir: dir.to_path_buf(),
        platform: CorePlatform::current(),
        compute_devices: vec![CoreEnvironment::cpu_device()],
        devices: None,
        websocket_token: Some("test-token".to_string()),
    };
    Config::open_with(env, MemoryStore::new())
}

struct Host {
    frame: SettingsFrame,
    config: Arc<Config>,
    theme: SegalTheme,
    resources: ResourcesPage,
    advanced: AdvancedPage,
    dialogs: QueuedDialogs,
    urls: RecordingUrlOpener,
    opened: Vec<PageId>,
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        let (width, _) = ui.window_size();
        let config = Arc::clone(&self.config);
        let cx = FrameContext {
            theme: &theme,
            config: &config,
            core: None,
            // The padding below.
            width: width - 24.0,
            in_scroll: false,
            absent_sections: &[],
            kept_pages: &[],
        };
        let mut frame = std::mem::take(&mut self.frame);
        ui.column()
            .fill()
            .p(12.0)
            .bg(theme.palette.canvas)
            .children(|ui| {
                frame.show(
                    ui,
                    &cx,
                    &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| match page.id() {
                        PageId::Resources => {
                            if let Some(ResourcesAction::OpenPage(target)) =
                                self.resources.show(ui, &theme, page, &config, None)
                            {
                                self.opened.push(target);
                            }
                        }
                        PageId::AdvancedSettings => {
                            self.advanced.show_rest(
                                ui,
                                &theme,
                                page,
                                &config,
                                None,
                                &self.urls,
                                &self.dialogs,
                            );
                        }
                        _ => page.pending(ui),
                    },
                );
            });
        self.frame = frame;
    }
}

struct Stage {
    _dir: tempfile::TempDir,
    app: Host,
    ctx: Context,
    target: Offscreen,
}

impl Stage {
    fn new(
        page: PageId,
        width: f32,
        height: f32,
        scale: f32,
        snapshot: Option<ResourcesSnapshot>,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = open_config(dir.path());
        let theme = SegalTheme::default();
        let mut frame = SettingsFrame::new();
        frame.open_page(page);
        let mut resources = ResourcesPage::new();
        if let Some(snap) = snapshot {
            resources.set_for_test(snap);
        }
        let app = Host {
            frame,
            config,
            theme,
            resources,
            advanced: AdvancedPage::new(),
            dialogs: QueuedDialogs::default(),
            urls: RecordingUrlOpener::default(),
            opened: Vec::new(),
        };
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let strategy = FontStrategy::discover_bundled_in(&[repo_root.as_path()]);
        let fonts = FontConfig::from_saved_family("", "Noto Sans JP")
            .with_strategy(strategy)
            .to_cpui_font_set();
        let target = Offscreen::with_fonts(width, height, scale, &fonts)
            .expect("offscreen with bundled Noto Sans JP");
        let ctx = Context::new(theme.to_cpui_theme());
        let mut stage = Self {
            _dir: dir,
            app,
            ctx,
            target,
        };
        stage.frame();
        stage.frame();
        stage
    }

    fn frame(&mut self) {
        self.ctx.frame(&mut self.target, &mut self.app);
    }

    fn all_texts(&self) -> Vec<String> {
        let tree = self.ctx.accessibility();
        tree.nodes
            .iter()
            .flat_map(|(_, node)| {
                [node.label(), node.value(), node.description()]
                    .into_iter()
                    .flatten()
                    .map(str::to_owned)
            })
            .collect()
    }

    fn find_button(&self, label_part: &str) -> Option<(NodeId, Rect)> {
        let tree = self.ctx.accessibility();
        for (id, node) in &tree.nodes {
            if matches!(node.role(), Role::Button | Role::CheckBox | Role::Switch)
                && node.label().is_some_and(|label| label.contains(label_part))
                && let Some(rect) = node_rect(node)
            {
                return Some((*id, rect));
            }
        }
        None
    }

    fn click_rect(&mut self, rect: Rect) {
        let pos = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
        self.ctx.input.pointer = Some(pos);
        self.ctx.input.pressed = true;
        self.ctx.input.down = true;
        self.frame();
        self.ctx.input.pressed = false;
        self.ctx.input.released = true;
        self.ctx.input.down = false;
        self.frame();
        self.ctx.input.released = false;
        self.frame();
    }

    /// The words the page shows, in reading order, and where.
    fn words(&self) -> Vec<(String, Rect)> {
        self.ctx
            .accessibility()
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Label)
            .filter_map(|(_, node)| {
                let words = node.value().or(node.label())?;
                Some((words.to_owned(), node_rect(node)?))
            })
            .collect()
    }

    /// Lets time pass until a tooltip that waits is there.
    fn settle(&mut self) {
        let start = self.ctx.input.time.unwrap_or_else(Instant::now);
        for ms in [0, 50, 200, 400] {
            self.ctx.input.time = Some(start + Duration::from_millis(ms));
            self.frame();
        }
    }

    /// What the card of the GPU memory shows of it.
    fn vram(&self) -> VramCard {
        let nodes = self.ctx.accessibility().nodes;
        let after = |from: usize, role: Role| {
            let next = nodes[from..].iter().position(|(_, n)| n.role() == role);
            from + next.unwrap_or_else(|| panic!("no {role:?} in the card"))
        };
        let words = |range: std::ops::Range<usize>| -> Vec<(String, Rect)> {
            nodes[range]
                .iter()
                .filter(|(_, n)| n.role() == Role::Label)
                .filter_map(|(_, n)| Some((n.value()?.to_owned(), node_rect(n)?)))
                .collect()
        };
        let heading = nodes
            .iter()
            .position(|(_, n)| n.role() == Role::Heading && n.label() == Some("GPUメモリ（VRAM）"))
            .expect("the card of the GPU memory");
        let measured = after(heading, Role::Meter);
        let estimate = after(measured + 1, Role::Meter);
        let mut legend = words(measured..estimate);
        let (forecast, _) = legend.pop().expect("what the estimate adds up to");
        VramCard {
            figure: words(heading..measured)
                .into_iter()
                .take(2)
                .map(|(words, _)| words)
                .collect(),
            measured: node_rect(&nodes[measured].1).unwrap(),
            legend,
            forecast,
            estimate: node_rect(&nodes[estimate].1).unwrap(),
        }
    }

    /// The pixels of the last frame inside `area`, as `[red, green, blue]`.
    fn pixels(&self, area: Rect) -> Vec<((usize, usize), [u8; 3])> {
        let snap = self.target.snapshot();
        (area.y.ceil() as usize..(area.y + area.h) as usize)
            .flat_map(|y| (area.x.ceil() as usize..(area.x + area.w) as usize).map(move |x| (x, y)))
            .map(|(x, y)| {
                let argb = snap.pixels[y * snap.width as usize + x];
                let rgb = [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8];
                ((x, y), rgb)
            })
            .collect()
    }

    /// The bounds of what is painted in exactly `color` inside `area`.
    fn painted(&self, area: Rect, color: Color) -> Rect {
        let color = channels(color);
        let (xs, ys): (Vec<_>, Vec<_>) = self
            .pixels(area)
            .into_iter()
            .filter(|&(_, rgb)| rgb == color)
            .map(|(at, _)| at)
            .unzip();
        let span = |of: &[usize]| {
            let (first, last) = (of.iter().min().unwrap(), of.iter().max().unwrap());
            (*first as f32, (last - first + 1) as f32)
        };
        assert!(!xs.is_empty(), "nothing is {color:?} in {area:?}");
        let ((x, w), (y, h)) = (span(&xs), span(&ys));
        Rect::new(x, y, w, h)
    }

    /// The parts of the estimate's bar from the left, and the mark of the limit after them. A
    /// part is hatched, so it is told by what is not the empty track, which shows between two.
    fn parts(&self, bar: Rect) -> Vec<Rect> {
        let track = channels(self.app.theme.palette.track);
        let row = Rect::new(bar.x, (bar.y + bar.h / 2.).floor(), bar.w, 1.);
        let mut parts: Vec<Rect> = Vec::new();
        for ((x, _), _) in self
            .pixels(row)
            .into_iter()
            .filter(|&(_, rgb)| rgb != track)
        {
            match parts.last_mut() {
                Some(part) if part.x + part.w == x as f32 => part.w += 1.,
                _ => parts.push(Rect::new(x as f32, bar.y, 1., bar.h)),
            }
        }
        parts
    }

    /// Whether the swatch before the words at `at` is filled with `color`. The others show it in
    /// a frame or under a hatch.
    fn swatch_is_filled(&self, at: Rect, color: Color) -> bool {
        let swatch = self.painted(Rect::new(at.x - 18., at.y, 17., at.h), color);
        let inside = Rect::new(swatch.x + 2., swatch.y + 2., swatch.w - 4., swatch.h - 4.);
        let pixels = self.pixels(inside);
        assert!(pixels.len() > 20, "a swatch of {swatch:?} beside {at:?}");
        pixels.iter().all(|&(_, rgb)| rgb == channels(color))
    }

    /// Rests the pointer at `(x, y)` until a tooltip is due, and returns its words.
    fn tooltip_at(&mut self, x: f32, y: f32) -> Option<String> {
        self.ctx.input.pointer = Some((x, y));
        self.settle();
        let nodes = self.ctx.accessibility().nodes;
        let (_, tip) = nodes.iter().find(|(_, n)| n.role() == Role::Tooltip)?;
        let words = |n: &Node| n.value().or(n.label()).map(str::to_owned);
        words(tip).or_else(|| {
            nodes
                .iter()
                .filter(|(id, _)| tip.children().contains(id))
                .find_map(|(_, n)| words(n))
        })
    }

    fn write_ppm(&self, path: &Path) {
        let snap = self.target.snapshot();
        let mut out = Vec::with_capacity(32 + (snap.width * snap.height * 3) as usize);
        out.extend_from_slice(format!("P6\n{} {}\n255\n", snap.width, snap.height).as_bytes());
        for &px in &snap.pixels {
            let r = ((px >> 16) & 0xff) as u8;
            let g = ((px >> 8) & 0xff) as u8;
            let b = (px & 0xff) as u8;
            out.push(r);
            out.push(g);
            out.push(b);
        }
        std::fs::write(path, out).unwrap();
    }
}

/// The GPU memory on the page: how much it holds, and the bars of what is measured and of the
/// estimate, with the words under the one and over the other.
struct VramCard {
    figure: Vec<String>,
    measured: Rect,
    legend: Vec<(String, Rect)>,
    forecast: String,
    estimate: Rect,
}

fn channels(color: Color) -> [u8; 3] {
    [color.r, color.g, color.b].map(|channel| (channel * 255.0).round() as u8)
}

fn node_rect(node: &Node) -> Option<Rect> {
    let b = node.bounds()?;
    Some(Rect::new(
        b.x0 as f32,
        b.y0 as f32,
        (b.x1 - b.x0) as f32,
        (b.y1 - b.y0) as f32,
    ))
}

fn sample_predictions() -> [Prediction; 6] {
    [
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
    ]
}

/// Scenario 1: No models acquired / everything off.
fn snap_no_models() -> ResourcesSnapshot {
    let machine = Machine {
        gpu: Some(8 * GIB),
        ram: Some(32 * GIB),
    };
    let (vram_limit, ram_limit) = Budget::limits(machine, 4);
    let predictions = [
        Prediction::default(),
        Prediction::default(),
        Prediction::default(),
        Prediction {
            load: Load {
                vram: 0,
                ram: 56 * MIB,
            },
            measured: true,
            cpu: CpuLoad::Medium,
        },
        Prediction::default(),
        Prediction::default(),
    ];
    ResourcesSnapshot {
        usage: UsageReading {
            state: UsageState::Ready,
            age_ms: Some(120),
            gpu_name: Some("NVIDIA GeForce RTX 3060 Ti".into()),
            vram: Some(MeasuredMemory {
                app: AppUsage {
                    speech: 0,
                    conversion: 0,
                    other: 92 * MIB,
                },
                size: Some(8 * GIB),
                used: Some(1650 * MIB),
                line: Some(4 * GIB),
            }),
            ram: Some(MeasuredMemory {
                app: AppUsage {
                    speech: 0,
                    conversion: 0,
                    other: 185 * MIB,
                },
                size: Some(32 * GIB),
                used: Some(9 * GIB),
                line: Some(28 * GIB),
            }),
            cpu: Some(CpuShare {
                speech: 0.0,
                conversion: 0.0,
                other: 0.6,
            }),
            level: Some(UsageLevel::Within),
        },
        outlook: Some(Outlook {
            machine,
            vram_limit,
            ram_limit,
            predictions,
            kinds: [None; 6],
            on: [false; 6],
            recognition_apart: false,
            left_running: Load::default(),
            after_stop: Load::default(),
        }),
        model_labels: [None, None, None, Some("PP-OCRv6".into()), None, None],
        held: Vec::new(),
        hold_history: Vec::new(),
        translation_reloading: false,
        safe_mode: true,
        deduction_gib: 4,
        plugins: Default::default(),
    }
}

/// Scenario 2: Multiple resident models running comfortably inside budget.
fn snap_multi_models() -> ResourcesSnapshot {
    let machine = Machine {
        gpu: Some(12 * GIB),
        ram: Some(32 * GIB),
    };
    let (vram_limit, ram_limit) = Budget::limits(machine, 4);
    let predictions = sample_predictions();
    ResourcesSnapshot {
        usage: UsageReading {
            state: UsageState::Ready,
            age_ms: Some(80),
            gpu_name: Some("NVIDIA GeForce RTX 4070".into()),
            vram: Some(MeasuredMemory {
                app: AppUsage {
                    speech: 3680 * MIB,
                    conversion: 0,
                    other: 190 * MIB,
                },
                size: Some(12 * GIB),
                used: Some(6200 * MIB),
                line: Some(8 * GIB),
            }),
            ram: Some(MeasuredMemory {
                app: AppUsage {
                    speech: 410 * MIB,
                    conversion: 0,
                    other: 920 * MIB,
                },
                size: Some(32 * GIB),
                used: Some(14 * GIB),
                line: Some(28 * GIB),
            }),
            cpu: Some(CpuShare {
                speech: 1.8,
                conversion: 0.0,
                other: 2.4,
            }),
            level: Some(UsageLevel::Within),
        },
        outlook: Some(Outlook {
            machine,
            vram_limit,
            ram_limit,
            predictions,
            kinds: [None; 6],
            on: [true, true, false, false, true, false],
            recognition_apart: false,
            left_running: Load::default(),
            after_stop: Load {
                vram: 0,
                ram: 674 * MIB,
            },
        }),
        model_labels: [
            Some("m2m100_418M-ct2-int8".into()),
            Some("qwen3-asr-06b-q8".into()),
            Some("qwen3-asr-06b-q8".into()),
            Some("PP-OCRv6".into()),
            Some("irodori-v5-q8".into()),
            Some("custom-voice.pth".into()),
        ],
        held: Vec::new(),
        hold_history: Vec::new(),
        translation_reloading: false,
        safe_mode: true,
        deduction_gib: 4,
        plugins: Default::default(),
    }
}

/// Scenario 3: Over-budget state (synthetic tight reserve, no real GPU memory allocation!).
fn snap_over_budget() -> ResourcesSnapshot {
    let machine = Machine {
        gpu: Some(8 * GIB),
        ram: Some(16 * GIB),
    };
    let (vram_limit, ram_limit) = Budget::limits(machine, 4);
    let predictions = sample_predictions();
    let held_rvc = HeldFeature {
        feature: Feature::Rvc,
        resource: Resource::Vram,
        predicted_bytes: (1007 + 2888 + 1341) * MIB,
        limit_bytes: 4 * GIB,
        adds_bytes: 1341 * MIB,
    };
    let history = vec![SafeModeHoldRecord {
        feature: CoreFeature::Rvc,
        resource: Resource::Vram,
        predicted_bytes: (1007 + 2888 + 1341) * MIB,
        limit_bytes: 4 * GIB,
        deduction_gib: 4,
        active_features: vec![
            CoreFeature::Translation,
            CoreFeature::TranscriptionSend,
            CoreFeature::Tts,
        ],
        measured_app_bytes: Some(4280 * MIB),
        measured_whole_bytes: Some(6500 * MIB),
        recorded_at: Instant::now(),
    }];
    ResourcesSnapshot {
        usage: UsageReading {
            state: UsageState::Ready,
            age_ms: Some(140),
            gpu_name: Some("NVIDIA GeForce RTX 3060 Ti".into()),
            vram: Some(MeasuredMemory {
                app: AppUsage {
                    speech: 4060 * MIB,
                    conversion: 0,
                    other: 220 * MIB,
                },
                size: Some(8 * GIB),
                used: Some(6500 * MIB),
                line: Some(4 * GIB),
            }),
            ram: Some(MeasuredMemory {
                app: AppUsage {
                    speech: 420 * MIB,
                    conversion: 0,
                    other: 980 * MIB,
                },
                size: Some(16 * GIB),
                used: Some(10 * GIB),
                line: Some(12 * GIB),
            }),
            cpu: Some(CpuShare {
                speech: 2.3,
                conversion: 0.0,
                other: 3.1,
            }),
            level: Some(UsageLevel::OverLine),
        },
        outlook: Some(Outlook {
            machine,
            vram_limit,
            ram_limit,
            predictions,
            kinds: [None; 6],
            on: [true, true, false, false, true, false],
            recognition_apart: false,
            left_running: Load::default(),
            after_stop: Load {
                vram: 0,
                ram: 674 * MIB,
            },
        }),
        model_labels: [
            Some("m2m100_418M-ct2-int8".into()),
            Some("qwen3-asr-06b-q8".into()),
            Some("qwen3-asr-06b-q8".into()),
            Some("PP-OCRv6".into()),
            Some("irodori-v5-q8".into()),
            Some("custom-voice.pth".into()),
        ],
        held: vec![held_rvc],
        hold_history: history,
        translation_reloading: true,
        safe_mode: true,
        deduction_gib: 4,
        plugins: Default::default(),
    }
}

#[test]
fn renders_no_models_state_in_japanese_and_english() {
    {
        let _lang = astarot_i18n::testing::use_language("ja");
        let stage = Stage::new(
            PageId::Resources,
            1080.0,
            960.0,
            1.0,
            Some(snap_no_models()),
        );
        let texts = stage.all_texts();
        assert!(
            texts.iter().any(|t| t.contains("安全モードと予算")),
            "{texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t.contains("現在、安全モードで止めている機能はありません")),
            "{texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("有効な機能はありません")),
            "{texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("モデル未設定")),
            "{texts:?}"
        );
    }
    {
        let _lang = astarot_i18n::testing::use_language("en");
        let stage = Stage::new(
            PageId::Resources,
            1080.0,
            960.0,
            1.0,
            Some(snap_no_models()),
        );
        let texts = stage.all_texts();
        assert!(
            texts.iter().any(|t| t.contains("Safe mode and budget")),
            "{texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|t| t.contains("Safe mode is not holding any feature off right now.")),
            "{texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("No model set")),
            "{texts:?}"
        );
    }
}

#[test]
fn renders_multiple_resident_models_and_toggles_preview_without_hover() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(
        PageId::Resources,
        1080.0,
        1100.0,
        1.0,
        Some(snap_multi_models()),
    );
    let texts = stage.all_texts();
    assert!(
        texts.iter().any(|t| t.contains("irodori-v5-q8")),
        "{texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("qwen3-asr-06b-q8")),
        "{texts:?}"
    );
    assert_eq!(stage.app.resources.preview(), None);

    // Activate RVC's "グラフで確認" preview button without relying on canvas hover.
    let (_, btn_rect) = stage
        .find_button("ボイスチェンジャー")
        .expect("accessible preview button for RVC");
    stage.click_rect(btn_rect);
    assert_eq!(stage.app.resources.preview(), Some(Feature::Rvc));
}

#[test]
fn renders_over_budget_holds_reloading_badge_and_session_history() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(
        PageId::Resources,
        1080.0,
        1180.0,
        1.0,
        Some(snap_over_budget()),
    );
    let texts = stage.all_texts();
    assert!(
        texts.iter().any(|t| t.contains("VRChatの分まで使用中")),
        "{texts:?}"
    );
    assert!(texts.iter().any(|t| t.contains("VRAM見込み")), "{texts:?}");
    assert!(
        texts.iter().any(|t| t.contains("モデル切り替え中")),
        "shows #2118 reload badge: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|t| t.contains("このセッションの制限履歴（1件）")),
        "{texts:?}"
    );

    // Clicking "モデルを変更" navigates to that feature's settings page (RVC).
    let (_, open_rect) = stage
        .find_button("モデルを変更")
        .expect("open settings button on hold card");
    stage.click_rect(open_rect);
    assert_eq!(stage.app.opened, vec![PageId::Rvc]);
}

#[test]
fn renders_cleanly_at_narrow_width_and_handles_integrated_gpu_and_failed_usage() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut snap = snap_no_models();
    snap.usage.state = UsageState::Failed;
    snap.usage.vram = None;
    snap.usage.gpu_name = None;
    snap.outlook.as_mut().unwrap().machine.gpu = None;
    snap.outlook.as_mut().unwrap().vram_limit = None;

    let stage = Stage::new(PageId::Resources, 620.0, 960.0, 1.0, Some(snap));
    let texts = stage.all_texts();
    assert!(
        texts.iter().any(|t| t.contains("専用GPUが見つかりません")),
        "{texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|t| t.contains("実測は取得できませんでした")),
        "{texts:?}"
    );
    assert!(
        stage.app.frame.layout().narrow,
        "620px uses narrow frame layout"
    );
}

#[test]
fn the_page_follows_its_frame_as_the_window_narrows() {
    for language in ["ja", "en"] {
        let _lang = astarot_i18n::testing::use_language(language);
        let mut stage = Stage::new(PageId::Resources, 1280.0, 2400.0, 1.0, Some(snap_over_budget()));
        // The last leaves the frame what the smallest window leaves it beside the sidebar.
        for width in [724.0f32, 484.0, 362.0, 322.0] {
            stage.target = Offscreen::new(width, 2400.0, 1.0).expect("offscreen");
            for _ in 0..4 {
                stage.frame();
            }
            let tree = stage.ctx.accessibility();
            let out = tree.nodes.iter().find(|(_, node)| node.bounds().is_some_and(|bounds| bounds.x1 > f64::from(width) - 11.5));
            assert!(out.is_none(), "{language} at {width}: {out:?}");
        }
    }
}

#[test]
fn leaving_page_clears_polling_state() {
    let mut page = ResourcesPage::new();
    assert!(!page.is_polling());
    page.left();
    assert!(!page.is_polling());
}

#[test]
#[ignore = "writes PPM screenshots to ASTAROT_SHOT_DIR for visual review"]
fn capture_visual_screenshots() {
    let out_dir = PathBuf::from(std::env::var("ASTAROT_SHOT_DIR").expect("ASTAROT_SHOT_DIR"));
    std::fs::create_dir_all(&out_dir).unwrap();

    // 0. Before: Advanced Settings safe mode section scrolled into view (toggle + dropdown only, no graph).
    {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut stage = Stage::new(PageId::AdvancedSettings, 1060.0, 900.0, 1.5, None);
        let _ = stage.app.config.write(keys::SAFE_MODE, true);
        stage.app.frame.open_setting("advanced.safe_mode");
        for _ in 0..4 {
            stage.frame();
        }
        stage.write_ppm(&out_dir.join("00_before_advanced_safe_mode_ja.ppm"));
    }

    // 1. After: No models acquired (JA, wide).
    {
        let _lang = astarot_i18n::testing::use_language("ja");
        let stage = Stage::new(
            PageId::Resources,
            1060.0,
            1180.0,
            1.5,
            Some(snap_no_models()),
        );
        stage.write_ppm(&out_dir.join("01_after_no_models_ja.ppm"));
    }

    // 2. After: Multiple resident models (JA, wide).
    {
        let _lang = astarot_i18n::testing::use_language("ja");
        let stage = Stage::new(
            PageId::Resources,
            1060.0,
            1220.0,
            1.5,
            Some(snap_multi_models()),
        );
        stage.write_ppm(&out_dir.join("02_after_multi_models_ja.ppm"));
    }

    // 3. After: Over budget + held feature + preview on graph + #2118 reloading badge (JA, wide).
    {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut stage = Stage::new(
            PageId::Resources,
            1060.0,
            1340.0,
            1.5,
            Some(snap_over_budget()),
        );
        stage.app.resources.set_preview_for_test(Some(Feature::Rvc));
        stage.frame();
        stage.frame();
        stage.write_ppm(&out_dir.join("03_after_over_budget_ja.ppm"));
    }

    // 4. After: Over budget (EN, wide).
    {
        let _lang = astarot_i18n::testing::use_language("en");
        let mut stage = Stage::new(
            PageId::Resources,
            1060.0,
            1340.0,
            1.5,
            Some(snap_over_budget()),
        );
        stage.app.resources.set_preview_for_test(Some(Feature::Rvc));
        stage.frame();
        stage.frame();
        stage.write_ppm(&out_dir.join("04_after_over_budget_en.ppm"));
    }

    // 5. After: Over budget (JA, narrow 640px).
    {
        let _lang = astarot_i18n::testing::use_language("ja");
        let mut stage = Stage::new(
            PageId::Resources,
            640.0,
            1480.0,
            1.5,
            Some(snap_over_budget()),
        );
        stage.app.resources.set_preview_for_test(Some(Feature::Rvc));
        stage.frame();
        stage.frame();
        stage.write_ppm(&out_dir.join("05_after_over_budget_narrow_ja.ppm"));
    }
}

#[test]
#[ignore = "writes deterministic resource views under ASTAROT_SHOT_DIR"]
fn resource_review_views() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let dir = PathBuf::from(std::env::var("ASTAROT_SHOT_DIR").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    for (name, w, h, scale, mut snapshot) in [
        ("usage", 1280., 720., 100, snap_multi_models()),
        ("late-gpu", 1280., 720., 100, snap_multi_models()),
        ("changed-gpu", 1280., 720., 100, snap_multi_models()),
        ("reserve-six", 1280., 720., 100, snap_multi_models()),
        ("idle", 1280., 720., 100, snap_no_models()),
        ("held", 1280., 720., 100, snap_over_budget()),
        ("whole", 1280., 1560., 100, snap_over_budget()),
        ("whole-narrow", 640., 1800., 100, snap_over_budget()),
        ("missing", 1280., 720., 100, snap_no_models()),
        ("large", 1280., 720., 200, snap_over_budget()),
        ("short", 860., 400., 100, snap_over_budget()),
        ("narrow", 640., 720., 100, snap_multi_models()),
    ] {
        match name {
            "late-gpu" => snapshot.outlook.as_mut().unwrap().machine.gpu = None,
            "changed-gpu" => snapshot.usage.vram.as_mut().unwrap().size = Some(16 * GIB),
            "reserve-six" => snapshot.deduction_gib = 6,
            _ => {}
        }
        if name == "missing" {
            snapshot.usage.vram = None;
            snapshot.usage.gpu_name = None;
            snapshot.outlook.as_mut().unwrap().machine.gpu = None;
            snapshot.outlook.as_mut().unwrap().vram_limit = None;
        }
        let mut stage = Stage::new(PageId::Resources, w, h, 1., Some(snapshot.clone()));
        stage.app.theme = stage.app.theme.with_ui_scaling(scale);
        stage.ctx = Context::new(stage.app.theme.to_cpui_theme());
        stage.ctx.set_window_focused(true);
        for _ in 0..6 {
            stage.frame();
        }
        stage.write_ppm(&dir.join(format!("{name}.ppm")));
        if name == "usage" {
            let (_, rect) = stage.find_button("安全モード").unwrap();
            stage.ctx.input.pointer = Some((rect.x + rect.w / 2., rect.y + rect.h / 2.));
            for _ in 0..5 {
                stage.frame();
            }
            stage.write_ppm(&dir.join("hover.ppm"));
            stage.ctx.input.pointer = None;
            snapshot.usage.vram.as_mut().unwrap().app.speech += 1024 * MIB;
            stage.app.resources.set_for_test(snapshot);
            for _ in 0..5 {
                stage.frame();
            }
            stage.write_ppm(&dir.join("update.ppm"));
        }
    }
}

#[test]
fn missing_usage_does_not_imply_spare_capacity_even_with_a_known_gpu() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut snap = snap_multi_models();
    snap.usage.vram = None;
    let stage = Stage::new(PageId::Resources, 1280., 720., 1., Some(snap));
    let texts = stage.all_texts();
    assert!(texts.iter().any(|t| t.contains("GPUの使用量を測れません")));
    assert!(
        !texts
            .iter()
            .any(|t| t.contains("余裕あり") || t.contains("専用GPUが見つかりません"))
    );
}

/// Figures, states and warnings stay on the page. What explains them is in the tooltip of the "i"
/// beside them, which the keyboard reaches and assistive technology reads as its description.
#[test]
fn the_page_shows_no_explanations_and_keeps_them_behind_their_marks() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut off = snap_multi_models();
    off.safe_mode = false;
    let mut integrated = snap_no_models();
    integrated.usage.vram = None;
    integrated.usage.gpu_name = None;
    integrated.outlook.as_mut().unwrap().machine.gpu = None;
    integrated.outlook.as_mut().unwrap().vram_limit = None;
    let forecast = "斜線は見込みで、実測ではありません。";
    for (name, snap, words, hints) in [
        ("within", snap_multi_models(), vec!["余裕あり"], vec![forecast, "上限より下に収まっています。", "2秒ごとに更新します。"]),
        (
            "over",
            snap_over_budget(),
            vec!["VRChatの分まで使用中", "VRAM見込み", "制限中", "を超過", "この機能 +", "モデルを変更", "たった今", "を制限しました"],
            vec![forecast, "VRChatのために残したいメモリまで使っています。", "どれかをオフにするか、軽いモデルに変えてください。", "残す分 4 GiB", "制限時の実測：ASTAROT"],
        ),
        ("off", off, vec!["安全モードはオフです"], vec![forecast, "予算上限による制限はかかりません"]),
        ("integrated", integrated, vec!["専用GPUが見つかりません", "有効な機能はありません"], vec![forecast, "空き容量は不明です"]),
    ] {
        let stage = Stage::new(PageId::Resources, 1280., 1400., 1., Some(snap));
        let nodes = stage.ctx.accessibility().nodes;
        let drawn: Vec<_> = nodes.iter().filter_map(|(_, n)| n.value()).collect();
        let buttons = nodes.iter().filter(|(_, n)| n.role() == cpui::accesskit::Role::Button).filter_map(|(_, n)| n.label());
        let seen: Vec<_> = drawn.iter().copied().chain(buttons).collect();
        for word in words {
            assert!(seen.iter().any(|said| said.contains(word)), "{name} {word}: {seen:?}");
        }
        for hint in hints {
            assert!(nodes.iter().any(|(_, n)| n.role() == cpui::accesskit::Role::Button && n.description().is_some_and(|said| said.contains(hint))), "{name}: {hint}");
            assert!(!drawn.iter().any(|said| said.contains(hint)), "{name}: {hint}");
        }
        // The one sentence left says that nothing is held.
        let sentences: Vec<_> = drawn.iter().filter(|said| said.ends_with('。')).collect();
        assert!(sentences.iter().all(|said| said.contains("止めている機能はありません")), "{name}: {sentences:?}");
    }
}

#[test]
fn a_late_gpu_reading_does_not_invent_a_startup_budget() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut snap = snap_multi_models();
    let outlook = snap.outlook.as_mut().unwrap();
    outlook.machine.gpu = None;
    outlook.vram_limit = None;
    let stage = Stage::new(PageId::Resources, 1280., 720., 1., Some(snap));
    let texts = stage.all_texts();
    assert!(texts.iter().any(|t| t.contains("開始判定には上限がありません")));
    assert!(!texts.iter().any(|t| t.contains("余裕あり")));
}

#[test]
fn pointing_at_the_bars_names_what_is_drawn_there() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut snap = snap_multi_models();
    snap.outlook.as_mut().unwrap().left_running.vram = 512 * MIB;
    let mut stage = Stage::new(PageId::Resources, 1080., 1100., 1., Some(snap));
    stage.app.resources.set_preview_for_test(Some(Feature::Rvc));
    stage.settle();
    let palette = stage.app.theme.palette;
    let card = stage.vram();

    let speech = stage.painted(card.measured, palette.primary);
    let app = stage.painted(card.measured, palette.speaker_c);
    // The other apps stand at the far end. The room the limit leaves them is hatched, and free
    // as far as they do not fill it.
    // The ruler labels can also contain border-colored pixels. Sample the bar itself.
    let bar = Rect::new(card.measured.x, speech.y, card.measured.w, speech.h);
    let others = stage.painted(bar, palette.field_border);
    let free = Rect::new(
        app.x + app.w + 2.,
        app.y,
        others.x - app.x - app.w - 2.,
        app.h,
    );
    let parts = stage.parts(card.estimate);
    let [mic, tts, left, added, _limit] = parts[..] else {
        panic!("the parts of the estimate: {parts:?}");
    };
    for (part, said) in [
        (speech, "音声認識・読み上げ: 3.6 GiB（全体12.0 GiBの30%）"),
        (app, "本体（翻訳・OCR含む）: 190 MiB（全体12.0 GiBの2%）"),
        (free, "空き: 5.9 GiB（全体12.0 GiBの50%）"),
        (others, "ほかのアプリ: 2.3 GiB（全体12.0 GiBの19%）"),
        (mic, "マイク入力: 1007 MiB（全体12.0 GiBの8%）"),
        (tts, "テキスト読み上げ（TTS）: 2.8 GiB（全体12.0 GiBの24%）"),
        (left, "終了待ちのプロセス: 512 MiB（全体12.0 GiBの4%）"),
        (
            added,
            "オンにしたときの増加分（+ボイスチェンジャー（RVC））: 1.3 GiB（全体12.0 GiBの11%）",
        ),
    ] {
        for x in [part.x + 1., part.x + part.w - 1.] {
            let tooltip = stage.tooltip_at(x, part.y + part.h / 2.);
            assert_eq!(tooltip.as_deref(), Some(said), "{x} px, in {part:?}");
        }
    }
}

#[test]
fn pointing_where_a_bar_has_no_part_reads_out_the_whole_bar() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut snap = snap_multi_models();
    snap.usage.vram = None;
    let mut stage = Stage::new(PageId::Resources, 1080., 1100., 1., Some(snap));
    let card = stage.vram();
    let middle = |r: Rect| (r.x + r.w / 2., r.y + r.h / 2.);
    let past_the_estimate = (
        card.estimate.x + card.estimate.w - 5.,
        middle(card.estimate).1,
    );
    for ((x, y), said) in [
        // The bar without a reading must not be taken for free memory.
        (
            middle(card.measured),
            "GPUのメモリ（VRAM）グラフ：実測—、見込み3.8 GiB、上限8.0 GiB、全体12.0 GiB",
        ),
        (past_the_estimate, "すべての機能をオンにした場合 5.1 GiB"),
    ] {
        let tooltip = stage.tooltip_at(x, y);
        assert_eq!(tooltip.as_deref(), Some(said), "at {x}, {y}");
    }

    // The limit's name over the bar and the figures under it are no parts of it either.
    stage.app.resources.set_for_test(snap_multi_models());
    stage.settle();
    let bar = stage.vram().measured;
    for y in [bar.y + 5., bar.y + bar.h - 5.] {
        let tooltip = stage.tooltip_at(bar.x + 20., y);
        let said =
            "GPUのメモリ（VRAM）グラフ：実測3.8 GiB、見込み3.8 GiB、上限8.0 GiB、全体12.0 GiB";
        assert_eq!(tooltip.as_deref(), Some(said), "{y}, in {bar:?}");
    }
}

#[test]
fn every_part_is_listed_with_its_amount_and_swatch() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut snap = snap_multi_models();
    snap.usage.vram.as_mut().unwrap().app.conversion = 700 * MIB;
    let mut stage = Stage::new(PageId::Resources, 1080., 1100., 1., Some(snap.clone()));
    let palette = stage.app.theme.palette;
    // The name, the amount, the color of the swatch and whether it is filled with it.
    let rest = |others| {
        [
            ("ボイスチェンジャー", "700 MiB", palette.speaker_b, true),
            ("本体（翻訳・OCR含む）", "190 MiB", palette.speaker_c, true),
            ("空き", "5.9 GiB", palette.track, true),
            ("ほかのアプリ", others, palette.field_border, true),
            ("VRChatなどに残す分", "4.0 GiB", palette.track, false),
        ]
    };
    // A part that is wide enough holds its name itself. The legend has the others.
    let named_in_the_bar = |stage: &Stage| {
        let part = stage.painted(stage.vram().measured, palette.primary);
        let ink = channels(palette.on_primary);
        stage.pixels(part).iter().any(|&(_, rgb)| rgb == ink)
    };
    let check_legend = |stage: &Stage, parts: &[(&str, &str, Color, bool)]| {
        let legend = stage.vram().legend;
        let words: Vec<_> = legend.iter().map(|(words, _)| words.as_str()).collect();
        let listed: Vec<_> = parts.iter().flat_map(|part| [part.0, part.1]).collect();
        assert_eq!(words, listed);
        for (&(name, _, color, filled), at) in parts.iter().zip(legend.iter().step_by(2)) {
            assert_eq!(stage.swatch_is_filled(at.1, color), filled, "{name}");
        }
    };
    assert!(named_in_the_bar(&stage));
    check_legend(&stage, &rest("1.6 GiB"));

    // Only what needs it explains itself.
    let legend = stage.vram().legend;
    for (name, said) in [
        (
            "本体（翻訳・OCR含む）",
            Some(
                "ローカル翻訳とチャット読み取りはASTAROT本体と同じプロセスで動くため、実測では本体にまとめて集計されます。",
            ),
        ),
        ("空き", None),
        (
            "VRChatなどに残す分",
            Some("全体容量からVRChatなどのために残す4.0 GiBを引いた値が上限です。"),
        ),
    ] {
        let (_, at) = legend.iter().find(|(words, _)| words == name).unwrap();
        let tooltip = stage.tooltip_at(at.x + at.w / 2., at.y + at.h / 2.);
        assert_eq!(tooltip.as_deref(), said, "{name}");
    }

    // The parts of the estimate are the features, each in a row of its own.
    let words = stage.words();
    for (name, amount, state, color, on) in [
        ("マイク入力", "VRAM 1007 MiB", "オン", palette.primary, true),
        // One server hears both, so the second kind of recognition takes no more.
        (
            "聞き取り",
            "VRAM 0 MiB",
            "共有サーバー",
            palette.primary,
            false,
        ),
        (
            "テキスト読み上げ（TTS）",
            "VRAM 2.8 GiB",
            "オン",
            palette.speaker_a,
            true,
        ),
        (
            "ボイスチェンジャー（RVC）",
            "VRAM 1.3 GiB",
            "オフ",
            palette.speaker_b,
            false,
        ),
    ] {
        let row = words.iter().position(|(words, _)| words == name).unwrap();
        let [(_, at), (_, model), _, (vram, _), (shown, _)] = &words[row..row + 5] else {
            panic!("the row of {name}")
        };
        assert_eq!((vram.as_str(), shown.as_str()), (amount, state), "{name}");
        // The swatch stands between the lines of the name and of its model.
        let lines = Rect::new(at.x, at.y, at.w, model.y + model.h - at.y);
        assert_eq!(stage.swatch_is_filled(lines, color), on, "{name}");
    }

    let speech = ("音声認識・読み上げ", "400 MiB", palette.primary, true);
    snap.usage.vram.as_mut().unwrap().app.speech = 400 * MIB;
    stage.app.resources.set_for_test(snap);
    stage.settle();
    assert!(!named_in_the_bar(&stage));
    check_legend(&stage, &[&[speech][..], &rest("4.8 GiB")].concat());
}

#[test]
fn the_card_makes_up_no_amount_that_was_not_measured_or_set() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let check = |snap, figure: [&str; 2], legend: &[&str]| {
        let card = Stage::new(PageId::Resources, 1080., 1100., 1., Some(snap)).vram();
        assert_eq!(card.figure, figure);
        let words: Vec<_> = card
            .legend
            .iter()
            .map(|(words, _)| words.as_str())
            .collect();
        assert_eq!(words, legend);
        // No feature is estimated to take any.
        assert_eq!(card.forecast, "すべての機能をオンにした場合 0 MiB");
    };
    // No reading: neither parts nor free memory.
    let mut snap = snap_no_models();
    snap.usage.vram = None;
    check(snap, ["—", "/ 4.0 GiB"], &["VRChatなどに残す分", "4.0 GiB"]);

    // The GPU was not known at startup: safe mode has no limit for it and keeps nothing free.
    let mut snap = snap_no_models();
    snap.outlook.as_mut().unwrap().machine.gpu = None;
    // The driver does not say what the whole PC uses, so what is free is not known either.
    snap.usage.vram.as_mut().unwrap().used = None;
    check(snap, ["92", "MiB"], &["本体（翻訳・OCR含む）", "92 MiB"]);
}

#[test]
fn active_plugins_render_unmeasured_badge_on_both_vram_and_ram_graphs() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let badge_text = astarot_i18n::keys::cpui::resources::UNMEASURED_BADGE.to_string();

    let mut snap = snap_multi_models();
    for pred in &mut snap.outlook.as_mut().unwrap().predictions {
        pred.measured = true;
    }
    snap.plugins.active_nodes = 0;
    let without = Stage::new(PageId::Resources, 1080., 1800., 1., Some(snap.clone()));
    let count_without = without
        .words()
        .iter()
        .filter(|(words, _)| *words == badge_text)
        .count();
    assert_eq!(count_without, 0, "no unmeasured badge when all models are measured and no plugin is active");

    snap.plugins.active_nodes = 1;
    let with_plugin = Stage::new(PageId::Resources, 1080., 1800., 1., Some(snap));
    let count_with = with_plugin
        .words()
        .iter()
        .filter(|(words, _)| *words == badge_text)
        .count();
    assert_eq!(
        count_with, 2,
        "both VRAM and RAM memory graphs must render the unmeasured badge when active plugins exist"
    );
}
