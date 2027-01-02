//! The GPU report of the advanced settings: a check the user starts, its result read in full,
//! and the GitHub issue the user may open with it.
//!
//! The rules are the shipping app's (`GpuCheck.tsx`, `useGpuCheck.ts`, `gpuCheck.ts`):
//!
//! - The check runs only on a press, in the core, for a minute or more. Its state is asked for
//!   every second while it runs, and not while it does not.
//! - "Run the check" takes no press while a check is on its way or runs; "Stop" is shown only
//!   meanwhile.
//! - The result is shown only for a check that ran to its end: one line for each device, and
//!   the report as the core wrote it, which is all that would be sent.
//! - The app sends nothing. "Copy" puts the report on the clipboard; "Report on GitHub" copies
//!   it too and opens GitHub's form in the browser, with the report filled in while the address
//!   stays short enough.

use std::time::{Duration, Instant};

use astarot_core::dispatch::CoreCommand;
use astarot_i18n::keys::config_page::advanced_settings::gpu_check as text;
use astarot_i18n::tr;
use astarot_platform::{OpenUrlError, UrlOpener};
use cpui::Ui;
use segal_cpui::{ReadoutTone, SegalTheme};
use serde_json::Value;

use crate::core_link::{CoreLink, RequestSlot};
use crate::settings_frame::PageUi;

/// How often the state is asked for while a check runs.
pub const POLL_EVERY: Duration = Duration::from_millis(1000);
/// The check's row among the settings the search finds.
pub const ROW: &str = "advanced.gpu_check";
/// i18n-exempt: an address
const ISSUE_URL: &str = "https://github.com/kein5/astarot/issues/new";
/// GitHub refuses very long addresses; a longer report is pasted instead.
pub const ISSUE_URL_LIMIT: usize = 7000;
/// The code said when the core could not be asked.
const UNAVAILABLE: &str = "backend_unavailable";

/// Whether a check is under way, as this screen knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Idle,
    /// A start was sent and is not answered yet.
    Pending,
    Running,
}

/// What the screen shows of the core's check.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CheckView {
    pub phase: Phase,
    /// The number of the check, counted by the core.
    pub run: u64,
    pub step: Option<String>,
    /// How the last check ended: `done`, `cancelled` or `failed`.
    pub outcome: Option<String>,
    pub error: Option<String>,
    pub report: Option<Value>,
    /// The report as the core wrote it: what is shown, copied and sent, as it is.
    pub text: Option<String>,
}

fn words_of(value: &Value, name: &str) -> Option<String> {
    value.get(name).and_then(Value::as_str).filter(|words| !words.is_empty()).map(str::to_owned)
}

impl CheckView {
    /// Takes the polled state (`/get/data/gpu_check_state`). A value of another shape leaves the
    /// view as it was.
    pub fn after_state(&mut self, value: &Value) {
        let (Some(state), Some(run)) = (value.get("state").and_then(Value::as_str), value.get("run").and_then(Value::as_u64)) else {
            return;
        };
        let phase = match state {
            "idle" => Phase::Idle,
            "running" => Phase::Running,
            _ => return,
        };
        // A state of a check before the one this screen knows is older than what it shows: the
        // read that was on its way when a start was answered.
        if run < self.run {
            return;
        }
        // A start waits for its answer: an idle state from before it does not end it.
        if self.phase == Phase::Pending && phase == Phase::Idle && run <= self.run {
            return;
        }
        *self = Self {
            phase,
            run,
            step: words_of(value, "step"),
            outcome: words_of(value, "outcome"),
            error: words_of(value, "error_code"),
            report: value.get("report").filter(|report| report.is_object()).cloned(),
            text: words_of(value, "text"),
        };
    }

    /// Takes the answer of a start or a stop: `{state, run}`.
    pub fn after_answer(&mut self, value: &Value) {
        let Some(run) = value.get("run").and_then(Value::as_u64) else { return };
        if value.get("state").and_then(Value::as_str) == Some("running") {
            (self.phase, self.run, self.error) = (Phase::Running, run, None);
        } else if self.phase == Phase::Pending {
            // Refused (the app is closing): the next state says why.
            self.phase = Phase::Idle;
        }
    }

    /// The check could not be started, or ended with the core.
    pub fn fail(&mut self, code: &str) {
        self.phase = Phase::Idle;
        self.error = Some(if code.is_empty() { "gpu_check_failed".to_owned() } else { code.to_owned() });
    }

    /// Whether a result is shown: the check ran to its end and wrote a report.
    pub fn has_result(&self) -> bool {
        self.phase == Phase::Idle && self.outcome.as_deref() == Some("done") && self.text.is_some()
    }
}

/// One device the check ran on, with its speaking and its recognition run.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceRow {
    pub device: String,
    pub name: Option<String>,
    pub tts: Option<Value>,
    pub asr: Option<Value>,
}

/// One row for each device of the report, in its order (the CPU first).
pub fn device_rows(report: Option<&Value>) -> Vec<DeviceRow> {
    let Some(devices) = report.and_then(|report| report.get("devices")).and_then(Value::as_array) else {
        return Vec::new();
    };
    let run_of = |step: &str, device: &str| {
        report?.get(step)?.get("runs")?.as_array()?.iter().find(|run| run.get("device").and_then(Value::as_str) == Some(device)).cloned()
    };
    devices
        .iter()
        .filter_map(|entry| {
            let device = entry.get("device").and_then(Value::as_str)?;
            Some(DeviceRow { device: device.to_owned(), name: words_of(entry, "name"), tts: run_of("tts", device), asr: run_of("asr", device) })
        })
        .collect()
}

/// One run in words: whether it ran and how fast; a failure by its code. `asr` adds how far the
/// recognized text is from the CPU's.
pub fn run_words(run: Option<&Value>, asr: bool) -> String {
    let Some(run) = run else {
        return "—".to_owned();
    };
    if run.get("ok").and_then(Value::as_bool) != Some(true) {
        let code = run.get("error").and_then(Value::as_str).unwrap_or("-");
        return tr!(text::RUN_FAILED, code = code).to_string();
    }
    let mut parts = vec![text::RUN_OK.to_string()];
    if let Some(rtfx) = run.get("rtfx").and_then(Value::as_f64) {
        // The number as the report writes it: 8 for 8.0, 3.2 for 3.2.
        parts.push(tr!(text::RUN_SPEED, rtfx = format!("{rtfx}")).to_string());
    }
    if let Some(difference) = run.get("cer_to_cpu").and_then(Value::as_f64).filter(|_| asr) {
        parts.push(tr!(text::RUN_MATCH, percent = (difference * 100.0).round() as i64).to_string());
    }
    parts.join(&text::SEPARATOR.to_string())
}

/// The title of the issue: it names the first GPU, so that reports of one GPU are found together.
pub fn issue_title(report: Option<&Value>) -> String {
    let gpu = report
        .and_then(|report| report.get("devices"))
        .and_then(Value::as_array)
        .and_then(|devices| devices.iter().find(|entry| matches!(entry.get("kind").and_then(Value::as_str), Some("gpu" | "igpu"))))
        .and_then(|entry| words_of(entry, "name"));
    // i18n-exempt: the title of an issue of the project, which is kept in English
    format!("GPU report: {}", gpu.as_deref().unwrap_or("no GPU"))
}

/// A text as a part of an address, as JavaScript's `encodeURIComponent` writes it.
pub fn encode_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The form alone, without a title: for a GPU whose name the app may not put into an address.
pub fn issue_template_url() -> String {
    format!("{ISSUE_URL}?template=gpu_report.yml")
}

/// The form without the report: the report is pasted into it.
pub fn issue_form_url(report: Option<&Value>) -> String {
    format!("{ISSUE_URL}?template=gpu_report.yml&title={}", encode_component(&issue_title(report)))
}

/// The new issue with the GPU report form, and whether the report is filled in: it is while the
/// address stays short.
pub fn issue_url(report: Option<&Value>, report_text: &str) -> (String, bool) {
    let form = issue_form_url(report);
    let filled = format!("{form}&report={}", encode_component(report_text));
    if filled.len() <= ISSUE_URL_LIMIT { (filled, true) } else { (form, false) }
}

/// Why a check did not complete, in words where the code has its own.
pub fn error_words(code: &str) -> String {
    match code {
        "gpu_check_no_speech_build" => text::ERROR_NO_SPEECH_BUILD.to_string(),
        "gpu_check_devices_unreadable" => text::ERROR_DEVICES_UNREADABLE.to_string(),
        _ => tr!(text::FAILED, code = code).to_string(),
    }
}

/// The check over a [`CoreLink`].
#[derive(Default)]
pub struct GpuReport {
    view: CheckView,
    state_read: RequestSlot,
    start: RequestSlot,
    stop: RequestSlot,
    asked: Option<Instant>,
    /// Whether the state was read once since the core became ready: a check that was running
    /// before this screen looked is then shown.
    read_once: bool,
    was_ready: bool,
    /// Whether "Copy" was pressed for the report shown.
    copied: bool,
    /// Whether the form was opened without the report, which is then pasted.
    pasted: bool,
    /// The address the browser could not be opened with.
    link_failed: Option<String>,
    /// Whether "Stop" was pressed while the start waited for its answer: the stop is sent once
    /// the check runs, as the core takes no stop for a check that has not started.
    stop_wanted: bool,
}

impl GpuReport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn view(&self) -> &CheckView {
        &self.view
    }

    /// Takes the core's state as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, view: CheckView) {
        self.view = view;
    }

    /// Whether a start or a stop waits for the core: then the check is looked after also while
    /// another page is shown, so that a stop pressed before the check ran is still sent.
    pub fn waits_for_core(&self) -> bool {
        self.start.is_pending() || self.stop_wanted || self.stop.is_pending()
    }

    /// Once a frame while the page is shown: takes the answers, and asks for the state while a
    /// check is under way. Returns how long until the next look, while one is due.
    pub fn poll(&mut self, link: &CoreLink, now: Instant) -> Option<Duration> {
        let ready = link.is_ready();
        if ready != self.was_ready {
            // The core started or stopped: a check in progress ended with it.
            let was_busy = self.view.phase != Phase::Idle;
            *self = Self { was_ready: ready, view: std::mem::take(&mut self.view), ..Self::default() };
            // Another core counts its checks from the start again.
            self.view.run = 0;
            if was_busy {
                self.view.fail(UNAVAILABLE);
            }
        }
        if !ready {
            return None;
        }
        if let Some(reply) = self.start.poll(link) {
            match reply.outcome {
                Ok(answer) => self.view.after_answer(&answer),
                Err(error) => self.view.fail(error.error_code().unwrap_or(UNAVAILABLE)),
            }
            let stop = std::mem::take(&mut self.stop_wanted);
            if self.view.phase == Phase::Running {
                // The stop that was pressed before the check ran.
                if stop && !self.stop.is_pending() {
                    self.stop.send_command(link, CoreCommand::StopGpuCheck);
                }
            } else {
                // The check did not start, or ended before its start was answered: the answer
                // says nothing of why, so the state is read once more.
                (self.read_once, self.asked) = (false, None);
            }
        } else if self.view.phase == Phase::Pending && !self.start.is_pending() {
            // The start is gone without an answer: the link was replaced under it.
            self.view.fail(UNAVAILABLE);
            self.stop_wanted = false;
        }
        // The answer of a stop says only that the stop was taken: the core may still call the
        // check running while it winds down. Its end comes with the next reads of the state.
        let _ = self.stop.poll(link);
        if let Some(reply) = self.state_read.poll(link)
            && let Ok(state) = reply.outcome
        {
            let run = self.view.run;
            self.view.after_state(&state);
            if self.view.run != run {
                // Another check's report: what was said of the one before no longer holds.
                (self.copied, self.pasted, self.link_failed) = (false, false, None);
            }
        }
        let busy = self.view.phase != Phase::Idle;
        if !busy && self.read_once {
            self.asked = None;
            return None;
        }
        let due = self.asked.is_none_or(|asked| now.saturating_duration_since(asked) >= POLL_EVERY);
        if due && !self.state_read.is_pending() {
            self.asked = Some(now);
            self.read_once = true;
            self.state_read.send_command(link, CoreCommand::GetGpuCheckState);
        }
        if busy {
            // While a read waits in the core's queue, its answer wakes the screen: the next look
            // is not asked for sooner than the read after it would be.
            if self.state_read.is_pending() && due {
                return Some(POLL_EVERY);
            }
            Some(self.asked.map_or(Duration::ZERO, |asked| (asked + POLL_EVERY).saturating_duration_since(now)))
        } else {
            // A read that is still owed (one was on its way) is asked at the next look.
            (!self.read_once).then_some(Duration::from_millis(100))
        }
    }

    /// Draws the check: its buttons, how far it is, and its result.
    pub fn show(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, page: &mut PageUi<'_>, link: Option<&CoreLink>, urls: &dyn UrlOpener) {
        let ready = link.is_some_and(CoreLink::is_ready);
        let small = theme.typography.description;
        let quiet = theme.palette.description_text;
        let view = self.view.clone();
        let running = view.phase != Phase::Idle;
        let (mut start, mut stop, mut copy, mut report_issue) = (false, false, false, false);
        segal_cpui::view!(ui, theme, {
            <col class="w-full gap-sm">
                {
                    // Concise summary line; detailed measurement, privacy and precondition notes live on
                    // the section's info hint.
                    ui.text(text::DESC.to_string()).text_size(small).text_color(quiet);
                    segal_cpui::view!(ui, theme, {
                        <row class="w-full gap-sm items-center">
                            {
                                // Not while a stop waits for its answer either: the core's stop names no check,
                                // and one of the check before could stop the next.
                                let disabled = !ready || running || self.stop.is_pending() || self.stop_wanted;
                                let button = ui.button(tr!(text::START)).small().outline().disabled(disabled).response();
                                if !disabled {
                                    page.reveal_target(ui, ROW, &button);
                                }
                                start = button.clicked() && !disabled;
                                if running {
                                    let button = ui.button(tr!(text::STOP)).small().outline().disabled(!ready).response();
                                    page.tab_stop(&button);
                                    stop = button.clicked() && ready;
                                }
                            }
                        </row>
                    });
                    if running {
                        let step = match view.step.as_deref() {
                            Some("tts") => text::STEP_TTS,
                            Some("asr") => text::STEP_ASR,
                            _ => text::STEP_ENVIRONMENT,
                        };
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Info} message={&step.to_string()} />
                        });
                    } else {
                        if view.outcome.as_deref() == Some("cancelled") {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Info} message={&text::CANCELLED.to_string()} />
                            });
                        }
                        if let Some(code) = &view.error {
                            segal_cpui::view!(ui, theme, {
                                <status_readout tone={ReadoutTone::Failed} message={&error_words(code)} />
                            });
                        }
                    }
                    if !view.has_result() {
                        return;
                    }
                    let report_text = view.text.clone().unwrap_or_default();
                    let rows = device_rows(view.report.as_ref());
                    if !rows.is_empty() {
                        ui.text(tr!(text::TABLE_CAPTION)).text_size(small).text_color(quiet);
                        let separator = text::SEPARATOR.to_string();
                        snippet(ui, theme, |ui| {
                            for row in &rows {
                                let device = if row.device == "cpu" { text::CPU.to_string() } else { row.name.clone().unwrap_or_else(|| row.device.clone()) };
                                let speech = [text::COLUMN_TTS.to_string(), run_words(row.tts.as_ref(), false)].join(": ");
                                let recognition = [text::COLUMN_ASR.to_string(), run_words(row.asr.as_ref(), true)].join(": ");
                                ui.text(format!("{device} — {speech}{separator}{recognition}")).mono().text_size(small).selectable();
                            }
                        });
                    }
                    ui.text(tr!(text::REPORT_LABEL)).text_size(small).text_color(quiet);
                    snippet(ui, theme, |ui| {
                        let words = if self.copied { text::COPIED } else { text::COPY };
                        let button = segal_cpui::copy_button(ui, theme, &words.to_string(), &report_text);
                        page.tab_stop(&button);
                        copy = button.clicked();
                        ui.text(&report_text).mono().text_size(small).selectable();
                    });
                    segal_cpui::view!(ui, theme, {
                        <row class="w-full gap-sm items-center">
                            {
                                let button = ui.button(tr!(text::OPEN_ISSUE)).icon_end(cpui::IconName::ExternalLink).small().outline().response();
                                page.tab_stop(&button);
                                report_issue = button.clicked();
                            }
                        </row>
                    });
                    let (_, filled) = issue_url(view.report.as_ref(), &report_text);
                    let note = if filled && !self.pasted { text::ISSUE_NOTE } else { text::ISSUE_NOTE_PASTE };
                    ui.text(note.to_string()).text_size(small).text_color(quiet);
                    if let Some(url) = &self.link_failed {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Failed} message={&text::LINK_FAILED.to_string()} />
                        });
                        // i18n-exempt: a URL to copy
                        ui.text(url).mono().text_size(small).selectable();
                    }
                }
            </col>
        });

        if start
            && let Some(link) = link
        {
            (self.view.phase, self.view.error) = (Phase::Pending, None);
            // What the check before found is not this one's: it is not shown or copied again.
            (self.view.outcome, self.view.report, self.view.text, self.view.step) = (None, None, None, None);
            (self.copied, self.pasted, self.link_failed, self.stop_wanted) = (false, false, None, false);
            self.start.send_command(link, CoreCommand::StartGpuCheck);
            ui.request_repaint();
        }
        if stop && self.view.phase == Phase::Pending {
            // The core takes no stop for a check that has not started: it is sent once it runs.
            self.stop_wanted = true;
        } else if stop
            && let Some(link) = link
            && !self.stop.is_pending()
        {
            self.stop.send_command(link, CoreCommand::StopGpuCheck);
        }
        let report_text = view.text.unwrap_or_default();
        if copy || report_issue {
            // The report is on the clipboard too, for an address too long to carry it.
            if report_issue { ui.copy_text(&report_text); }
            self.copied = true;
            ui.request_repaint();
        }
        if report_issue {
            let (url, _) = issue_url(view.report.as_ref(), &report_text);
            let form = issue_form_url(view.report.as_ref());
            self.link_failed = match urls.open(&url) {
                Ok(()) => None,
                // A report the app may not put into an address (a character its list of links
                // rules out): the form alone is opened, and the report is pasted.
                Err(OpenUrlError::NotAllowed) => {
                    self.pasted = true;
                    // The title names the GPU, and may hold such a character too: then the form
                    // is opened without it.
                    let plain = issue_template_url();
                    [form, plain.clone()].iter().all(|address| urls.open(address).is_err()).then_some(plain)
                }
                Err(_) => Some(url),
            };
        }
    }
}

fn snippet(ui: &mut Ui<'_>, theme: &SegalTheme, contents: impl FnOnce(&mut Ui<'_>)) {
    ui.column().w_fill().p(theme.spacing.small).gap(theme.spacing.small)
        .bg(theme.palette.canvas).border(1., theme.palette.border).rounded(theme.radii.control).children(contents);
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn report() -> Value {
        json!({
            "devices": [
                { "device": "cpu", "kind": "cpu", "name": "A CPU" },
                { "device": "Vulkan0", "kind": "gpu", "name": "Radeon RX 7800 XT" },
            ],
            "tts": { "runs": [{ "device": "cpu", "ok": true, "rtfx": 3.2 }, { "device": "Vulkan0", "ok": false, "error": "load_failed" }] },
            "asr": { "runs": [{ "device": "cpu", "ok": true, "rtfx": 8.0, "cer_to_cpu": 0.0 }, { "device": "Vulkan0", "ok": true, "rtfx": 20.5, "cer_to_cpu": 0.125 }] },
        })
    }

    #[test]
    fn the_state_and_the_answers_move_the_view_as_the_shipping_app_does() {
        let mut view = CheckView::default();
        // A press: the start is on its way. An idle state from before it does not end it.
        view.phase = Phase::Pending;
        view.after_state(&json!({ "state": "idle", "run": 0 }));
        assert_eq!(view.phase, Phase::Pending);
        view.after_answer(&json!({ "state": "running", "run": 1 }));
        assert_eq!((view.phase, view.run), (Phase::Running, 1));
        view.after_state(&json!({ "state": "running", "run": 1, "step": "tts" }));
        assert_eq!(view.step.as_deref(), Some("tts"));
        assert!(!view.has_result());
        // Another shape leaves it as it was.
        view.after_state(&json!({ "state": "later", "run": 1 }));
        view.after_state(&json!("running"));
        assert_eq!(view.phase, Phase::Running);
        view.after_state(&json!({ "state": "idle", "run": 1, "outcome": "done", "report": report(), "text": "{}" }));
        assert!(view.has_result());
        // A check that was stopped, or failed, has no result to show.
        view.after_state(&json!({ "state": "idle", "run": 2, "outcome": "cancelled" }));
        assert!(!view.has_result());
        view.after_state(&json!({ "state": "idle", "run": 3, "outcome": "failed", "error_code": "gpu_check_no_speech_build" }));
        assert_eq!(view.error.as_deref(), Some("gpu_check_no_speech_build"));

        // A start the core refused while the app closes: free again.
        let mut refused = CheckView { phase: Phase::Pending, ..CheckView::default() };
        refused.after_answer(&json!({ "state": "idle", "run": 0 }));
        assert_eq!(refused.phase, Phase::Idle);
        refused.fail("");
        assert_eq!(refused.error.as_deref(), Some("gpu_check_failed"));
    }

    #[test]
    fn each_device_has_its_runs_in_words() {
        let _language = astarot_i18n::testing::use_language("en");
        let report = report();
        let rows = device_rows(Some(&report));
        assert_eq!(rows.iter().map(|row| row.device.as_str()).collect::<Vec<_>>(), ["cpu", "Vulkan0"]);
        assert_eq!(run_words(rows[0].tts.as_ref(), false), "Ran, 3.2× real time");
        assert_eq!(run_words(rows[1].tts.as_ref(), false), "Did not run (load_failed)");
        assert_eq!(run_words(rows[1].asr.as_ref(), true), "Ran, 20.5× real time, 13% different from the CPU");
        // The difference from the CPU is said of the recognition only.
        assert_eq!(run_words(rows[1].asr.as_ref(), false), "Ran, 20.5× real time");
        assert_eq!(run_words(None, true), "—");
        assert!(device_rows(None).is_empty());
        assert!(device_rows(Some(&json!({ "devices": "none" }))).is_empty());
        assert_eq!(error_words("gpu_check_devices_unreadable"), "speech.cpp did not list the GPUs.");
        assert_eq!(error_words("something_else"), "The check did not complete (something_else).");
    }

    #[test]
    fn the_issue_names_the_first_gpu_and_carries_the_report_while_the_address_is_short() {
        let report = report();
        assert_eq!(issue_title(Some(&report)), "GPU report: Radeon RX 7800 XT");
        assert_eq!(issue_title(None), "GPU report: no GPU");
        assert_eq!(encode_component("a b/c?d=é\n"), "a%20b%2Fc%3Fd%3D%C3%A9%0A");
        assert_eq!(encode_component("-_.!~*'()"), "-_.!~*'()");

        let (url, filled) = issue_url(Some(&report), "{\n  \"a\": 1\n}");
        assert!(filled);
        assert_eq!(url, "https://github.com/kein5/astarot/issues/new?template=gpu_report.yml&title=GPU%20report%3A%20Radeon%20RX%207800%20XT&report=%7B%0A%20%20%22a%22%3A%201%0A%7D");
        // The app may open both addresses.
        let scope = astarot_platform::UrlScope::app();
        assert!(scope.allows(&url));
        assert!(scope.allows(&issue_form_url(Some(&report))));

        let long = "x".repeat(ISSUE_URL_LIMIT);
        let (url, filled) = issue_url(Some(&report), &long);
        assert!(!filled);
        assert_eq!(url, issue_form_url(Some(&report)));
        assert_eq!(issue_template_url(), "https://github.com/kein5/astarot/issues/new?template=gpu_report.yml");
    }

    #[test]
    fn a_state_of_the_check_before_does_not_end_the_one_that_runs() {
        // The first read of the state was on its way when the start was answered.
        let mut view = CheckView { phase: Phase::Pending, ..CheckView::default() };
        view.after_answer(&json!({ "state": "running", "run": 1 }));
        view.after_state(&json!({ "state": "idle", "run": 0 }));
        assert_eq!((view.phase, view.run), (Phase::Running, 1));
        // The end of the same check is taken.
        view.after_state(&json!({ "state": "idle", "run": 1, "outcome": "cancelled" }));
        assert_eq!((view.phase, view.outcome.as_deref()), (Phase::Idle, Some("cancelled")));
        // And so is a later check.
        view.after_state(&json!({ "state": "running", "run": 2, "step": "tts" }));
        assert_eq!((view.phase, view.run), (Phase::Running, 2));
    }
}