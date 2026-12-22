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

    /// Lets what is on its way finish: a fold that opens, a tooltip that waits.
    fn settle(&mut self) {
        let start = self.ctx.input.time.unwrap_or_else(Instant::now);
        for ms in [0, 50, 200, 400] {
            self.ctx.input.time = Some(start + Duration::from_millis(ms));
            self.frame();
        }
    }

    /// Opens the breakdown under the first graph, the one of the VRAM, and returns its legend.
    fn open_legend(&mut self) -> Vec<(String, Rect)> {
        self.settle();
        let before = self.words();
        let (_, fold) = self.find_button("内訳").expect("the breakdown of the VRAM");
        self.click_rect(fold);
        self.settle();
        let after = self.words();
        let start = after
            .iter()
            .zip(&before)
            .take_while(|(new, old)| new.0 == old.0)
            .count();
        let added = after.len() - before.len();
        after[start..start + added].to_vec()
    }

    /// The graph of the VRAM, split between its two tracks: what is measured, and the estimate.
    fn vram_tracks(&self) -> [Rect; 2] {
        let tree = self.ctx.accessibility();
        let graph = tree
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == Role::Meter
                    && node.label().is_some_and(|l| l.contains("（VRAM）グラフ"))
            })
            .and_then(|(_, node)| node_rect(node))
            .expect("the graph of the VRAM");
        // The gap between the tracks lies a little under the middle.
        let split = (graph.h * 0.55).round();
        [
            Rect::new(graph.x, graph.y, graph.w, split),
            Rect::new(graph.x, graph.y + split, graph.w, graph.h - split),
        ]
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
    assert!(texts.iter().any(|t| t.contains("使用中の機能は止めません")));
}

#[test]
fn the_budget_rule_only_applies_when_safe_mode_is_on() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut snap = snap_multi_models();
    snap.safe_mode = false;
    let stage = Stage::new(PageId::Resources, 1280., 720., 1., Some(snap));
    let texts = stage.all_texts();
    assert!(texts.iter().any(|t| t.contains("余裕あり")));
    assert!(!texts.iter().any(|t| t.contains("使用中の機能は止めません")));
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
fn pointing_at_the_graph_names_what_is_drawn_there() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut stage = Stage::new(
        PageId::Resources,
        1080.,
        1100.,
        1.,
        Some(snap_multi_models()),
    );
    stage.app.resources.set_preview_for_test(Some(Feature::Rvc));
    stage.settle();
    let palette = stage.app.theme.palette;
    let [actual, estimate] = stage.vram_tracks();
    let middle = |r: Rect| (r.x + r.w / 2., r.y + r.h / 2.);

    let speech = stage.painted(actual, palette.primary);
    let app = stage.painted(actual, palette.speaker_c);
    let free = stage.painted(actual, palette.track);
    let mic = stage.painted(estimate, palette.primary);
    let tts = stage.painted(estimate, palette.speaker_a);
    // What other apps use is hatched and what turning a feature on adds is dashed, so neither
    // has one color to look for. Both start where the segment before them ends.
    let others = ((app.x + app.w + free.x) / 2., middle(app).1);
    let added = (tts.x + tts.w + 20., middle(tts).1);
    for ((x, y), said) in [
        (
            middle(speech),
            "音声認識・読み上げ: 3.6 GB（全体12.0 GBの30%）",
        ),
        (
            middle(app),
            "本体（翻訳・OCR含む）: 190 MB（全体12.0 GBの2%）",
        ),
        (others, "ほかのアプリ: 2.3 GB（全体12.0 GBの19%）"),
        (middle(free), "空き: 5.9 GB（全体12.0 GBの50%）"),
        (middle(mic), "マイク入力: 1007 MB（全体12.0 GBの8%）"),
        (
            middle(tts),
            "テキスト読み上げ（TTS）: 2.8 GB（全体12.0 GBの24%）",
        ),
        (
            added,
            "オンにしたときの増加分（+ボイスチェンジャー（RVC））: 1.3 GB（全体12.0 GBの11%）",
        ),
    ] {
        let tooltip = stage.tooltip_at(x, y);
        assert_eq!(tooltip.as_deref(), Some(said), "at {x}, {y}");
    }
}

#[test]
fn pointing_where_the_graph_has_no_segment_reads_out_the_whole_graph() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut snap = snap_multi_models();
    snap.usage.vram = None;
    let mut stage = Stage::new(PageId::Resources, 1080., 1100., 1., Some(snap));
    let whole = "GPUのメモリ（VRAM）グラフ：実測—、見込み3.8 GB、上限8.0 GB、全体12.0 GB";
    let track = stage.app.theme.palette.track;
    let [actual, estimate] = stage.vram_tracks();
    let (label, empty) = (actual.x + 5., stage.painted(estimate, track));
    for (x, y) in [
        // The track without a reading must not be taken for free memory.
        (empty.x + empty.w / 2., actual.y + actual.h * 0.7),
        // Past the estimate, and on the name of the track.
        (empty.x + empty.w / 2., empty.y + empty.h / 2.),
        (label, empty.y + empty.h / 2.),
    ] {
        let tooltip = stage.tooltip_at(x, y);
        assert_eq!(tooltip.as_deref(), Some(whole), "at {x}, {y}");
    }
}

#[test]
fn the_legend_lists_every_part_of_both_tracks_with_its_amount_and_swatch() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut snap = snap_multi_models();
    snap.usage.vram.as_mut().unwrap().app.conversion = 700 * MIB;
    snap.outlook.as_mut().unwrap().left_running.vram = 512 * MIB;
    let mut stage = Stage::new(PageId::Resources, 1080., 1100., 1., Some(snap));
    stage.app.resources.set_preview_for_test(Some(Feature::Rvc));
    let legend = stage.open_legend();
    let words: Vec<_> = legend.iter().map(|(words, _)| words.as_str()).collect();
    let palette = stage.app.theme.palette;
    // The name, the amount, and the color of a swatch that is filled with one. The others are
    // hatched, dashed or a rule.
    let actual = [
        ("音声認識・読み上げ", "3.6 GB", Some(palette.primary)),
        ("ボイスチェンジャー", "700 MB", Some(palette.speaker_b)),
        ("本体（翻訳・OCR含む）", "190 MB", Some(palette.speaker_c)),
        ("ほかのアプリ", "1.6 GB", None),
        ("空き", "5.9 GB", Some(palette.track)),
        ("VRChatなどに残す分", "4.0 GB", None),
    ];
    let estimate = [
        ("マイク入力", "1007 MB", Some(palette.primary)),
        ("テキスト読み上げ（TTS）", "2.8 GB", Some(palette.speaker_a)),
        ("終了待ちのプロセス", "512 MB", None),
        (
            "オンにしたときの増加分（+ボイスチェンジャー（RVC））",
            "1.3 GB",
            None,
        ),
    ];
    let listed = |parts: &[(&'static str, &'static str, Option<Color>)]| -> Vec<&str> {
        parts
            .iter()
            .flat_map(|&(name, amount, _)| [name, amount])
            .collect()
    };
    let expected = [
        vec!["実測", "ASTAROT合計", "4.5 GB"],
        listed(&actual),
        vec!["見込み"],
        listed(&estimate),
    ]
    .concat();
    assert_eq!(words, expected);

    for (name, _, fill) in actual.into_iter().chain(estimate) {
        let (_, at) = legend.iter().find(|(words, _)| words == name).unwrap();
        // The swatch is 10 px wide and ends 5 px before the name. A band across its middle
        // leaves out the rounded corners and is tall enough to meet a dash at the edge.
        let across = Rect::new(at.x - 14., at.y + at.h / 2. - 2., 8., 4.);
        let pixels: Vec<_> = stage
            .pixels(across)
            .into_iter()
            .map(|(_, rgb)| rgb)
            .collect();
        let one_color = pixels.iter().all(|&rgb| rgb == pixels[0]);
        assert_eq!(one_color, fill.is_some(), "{name}: {pixels:?}");
        if let Some(color) = fill {
            assert_eq!(pixels[0], channels(color), "{name}");
        }
    }

    // Only the part that needs it explains itself.
    for (name, said) in [
        (
            "本体（翻訳・OCR含む）",
            Some(
                "ローカル翻訳とチャット読み取りはASTAROT本体と同じプロセスで動くため、実測では本体にまとめて集計されます。",
            ),
        ),
        ("空き", None),
    ] {
        let (_, at) = legend.iter().find(|(words, _)| words == name).unwrap();
        let tooltip = stage.tooltip_at(at.x + at.w / 2., at.y + at.h / 2.);
        assert_eq!(tooltip.as_deref(), said, "{name}");
    }
}

#[test]
fn the_legend_makes_up_no_amount_that_was_not_measured_or_set() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let legend = |snap| {
        let mut stage = Stage::new(PageId::Resources, 1080., 1100., 1., Some(snap));
        let legend = stage.open_legend();
        legend
            .into_iter()
            .map(|(words, _)| words)
            .collect::<Vec<_>>()
    };
    // No reading: neither parts nor free memory. Nothing is on, so the estimate is zero.
    let mut snap = snap_no_models();
    snap.usage.vram = None;
    assert_eq!(
        legend(snap),
        [
            "実測",
            "—",
            "VRChatなどに残す分",
            "4.0 GB",
            "見込み",
            "0 MB"
        ]
    );

    // The GPU was not known at startup: safe mode has no limit for it and keeps nothing free.
    let mut snap = snap_no_models();
    snap.outlook.as_mut().unwrap().machine.gpu = None;
    // The driver does not say what the whole PC uses, so what is free is not known either.
    snap.usage.vram.as_mut().unwrap().used = None;
    assert_eq!(
        legend(snap),
        [
            "実測",
            "ASTAROT合計",
            "92 MB",
            "本体（翻訳・OCR含む）",
            "92 MB",
            "見込み",
            "0 MB"
        ]
    );
}
