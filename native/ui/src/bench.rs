//! Opt-in startup and scroll benchmark hooks for comparing `astarot-app` against the PoC.
//!
//! Disabled by default; activated only when `ASTAROT_CPUI_BENCH_READY=1`,
//! `ASTAROT_CPUI_EXIT_AFTER_MS=<ms>`, or `ASTAROT_CPUI_BENCH_SCROLL=1` is present in the
//! environment.

use std::io::Write as _;
use std::time::{Duration, Instant};

use cpui::{Response, Ui};

const BENCH_WARMUP_FRAMES: usize = 15;
const BENCH_MEASURE_FRAMES: usize = 180;

/// Opt-in benchmark state driven from [`cpui::App::ui`].
pub struct BenchHooks {
    emit_ready: bool,
    scroll_bench: bool,
    exit_deadline: Option<Instant>,
    exit_thread_started: bool,
    init_stage: u8,
    last_frame_elapsed: Option<Duration>,
    frame_idx: usize,
    last_frame_instant: Option<Instant>,
    frame_dts_ms: Vec<f64>,
    render_us: Vec<f64>,
    frame_ui_us: f64,
    scroll_done: bool,
}

impl BenchHooks {
    /// Reads benchmark flags from environment variables.
    pub fn from_env() -> Self {
        let emit_ready = std::env::var("ASTAROT_CPUI_BENCH_READY").as_deref() == Ok("1");
        let scroll_bench = std::env::var("ASTAROT_CPUI_BENCH_SCROLL").as_deref() == Ok("1");
        let exit_deadline = std::env::var("ASTAROT_CPUI_EXIT_AFTER_MS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .map(|ms| Instant::now() + Duration::from_millis(ms));
        Self {
            emit_ready,
            scroll_bench,
            exit_deadline,
            exit_thread_started: false,
            init_stage: 0,
            last_frame_elapsed: None,
            frame_idx: 0,
            last_frame_instant: None,
            frame_dts_ms: Vec::with_capacity(BENCH_MEASURE_FRAMES),
            render_us: Vec::with_capacity(BENCH_MEASURE_FRAMES),
            frame_ui_us: 0.0,
            scroll_done: false,
        }
    }

    /// Whether the scroll benchmark is asked for: it scrolls the list of core settings, which
    /// is drawn only with the developer tools.
    pub fn measures_the_list(&self) -> bool {
        self.scroll_bench
    }

    /// Disabled hooks for tests.
    pub fn disabled() -> Self {
        Self {
            emit_ready: false,
            scroll_bench: false,
            exit_deadline: None,
            exit_thread_started: false,
            init_stage: 2,
            last_frame_elapsed: None,
            frame_idx: 0,
            last_frame_instant: None,
            frame_dts_ms: Vec::new(),
            render_us: Vec::new(),
            frame_ui_us: 0.0,
            scroll_done: false,
        }
    }

    /// Runs start-of-frame lifecycle checks. Returns `true` if the app should quit this frame.
    pub fn begin_frame(&mut self, ui: &mut Ui<'_>) -> (bool, bool) {
        let frame_elapsed = ui.elapsed();
        let is_new_frame = self.last_frame_elapsed != Some(frame_elapsed);
        if is_new_frame {
            self.last_frame_elapsed = Some(frame_elapsed);
        }

        if self.init_stage == 0 {
            self.init_stage = 1;
            if let Some(deadline) = self.exit_deadline
                && !self.exit_thread_started
            {
                self.exit_thread_started = true;
                let waker = ui.waker();
                std::thread::spawn(move || {
                    if let Some(dur) = deadline.checked_duration_since(Instant::now()) {
                        std::thread::sleep(dur);
                    }
                    waker.wake();
                });
            }
        } else if self.init_stage == 1 && is_new_frame {
            self.init_stage = 2;
            if self.emit_ready {
                println!("ASTAROT_CPUI_READY");
                let _ = std::io::stdout().flush();
            }
        }

        if self.init_stage < 2 && (self.emit_ready || self.scroll_bench || self.exit_deadline.is_some()) {
            ui.request_repaint();
        }

        let should_quit = self
            .exit_deadline
            .is_some_and(|deadline| Instant::now() >= deadline);
        (is_new_frame, should_quit)
    }

    /// Records frame timings when scroll benchmarking is enabled. Returns `true` when finished.
    pub fn end_frame(
        &mut self,
        ui: &mut Ui<'_>,
        render_start: Instant,
        is_new_frame: bool,
        list_response: Option<&Response>,
        row_count: usize,
    ) -> bool {
        if self.init_stage != 2 || !self.scroll_bench || self.scroll_done {
            return false;
        }
        self.frame_ui_us += render_start.elapsed().as_secs_f64() * 1_000_000.0;
        if is_new_frame {
            let now = Instant::now();
            if let Some(prev) = self.last_frame_instant
                && self.frame_idx >= BENCH_WARMUP_FRAMES
            {
                let dt_ms = now.duration_since(prev).as_secs_f64() * 1000.0;
                self.frame_dts_ms.push(dt_ms);
                self.render_us.push(self.frame_ui_us);
            }
            self.frame_ui_us = 0.0;
            self.last_frame_instant = Some(now);
            self.frame_idx += 1;

            if self.frame_dts_ms.len() >= BENCH_MEASURE_FRAMES {
                self.scroll_done = true;
                println!("ASTAROT_CPUI_BENCH_RESULT {}", self.report_json());
                let _ = std::io::stdout().flush();
                return true;
            }

            if row_count > 1
                && let Some(lr) = list_response
            {
                let step = self.frame_idx;
                let half = (BENCH_WARMUP_FRAMES + BENCH_MEASURE_FRAMES) / 2;
                let max_row = row_count - 1;
                let target = if step <= half {
                    (step * max_row) / half.max(1)
                } else {
                    let back = step - half;
                    max_row.saturating_sub((back * max_row) / half.max(1))
                };
                ui.scroll_to_row(lr, target.min(max_row));
            }
        }
        ui.request_repaint();
        false
    }

    fn report_json(&self) -> String {
        let mut dts = self.frame_dts_ms.clone();
        dts.sort_by(f64::total_cmp);
        let mut rts = self.render_us.clone();
        rts.sort_by(f64::total_cmp);
        let n = dts.len().max(1);
        let avg_dt: f64 = dts.iter().sum::<f64>() / n as f64;
        let avg_fps = if avg_dt > 0.0 { 1000.0 / avg_dt } else { 0.0 };
        let pct = |arr: &[f64], p: f64| -> f64 {
            if arr.is_empty() {
                return 0.0;
            }
            let idx = ((arr.len() - 1) as f64 * p).round() as usize;
            arr[idx.min(arr.len() - 1)]
        };
        let over_16_7 = dts.iter().filter(|&&d| d > 16.7).count();
        let over_33_3 = dts.iter().filter(|&&d| d > 33.3).count();
        format!(
            concat!(
                "{{\"framework\":\"astarot-cpui\",",
                "\"frames\":{},",
                "\"avg_fps\":{:.2},",
                "\"dt_avg_ms\":{:.3},",
                "\"dt_p50_ms\":{:.3},",
                "\"dt_p95_ms\":{:.3},",
                "\"dt_p99_ms\":{:.3},",
                "\"dt_max_ms\":{:.3},",
                "\"over_16_7ms\":{},",
                "\"over_33_3ms\":{},",
                "\"render_p50_us\":{:.1},",
                "\"render_p95_us\":{:.1}}}"
            ),
            dts.len(),
            avg_fps,
            avg_dt,
            pct(&dts, 0.50),
            pct(&dts, 0.95),
            pct(&dts, 0.99),
            dts.last().copied().unwrap_or(0.0),
            over_16_7,
            over_33_3,
            pct(&rts, 0.50),
            pct(&rts, 0.95),
        )
    }
}
