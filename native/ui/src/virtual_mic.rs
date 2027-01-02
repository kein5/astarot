//! The virtual microphone guide: how to get a virtual cable, whether one is found, and a test
//! sound that says whether the cable carries the voice.
//!
//! On Windows the app cannot make a virtual microphone, so text to speech and the voice
//! changer need a virtual cable installed apart from it. The rules are the shipping app's
//! (`VirtualMicGuideController.tsx`, `useVirtualMic.ts`, `virtualMic.ts`):
//!
//! - The guide never opens by itself. It opens from its row, and changes no setting and no
//!   device choice.
//! - While it is open and no cable is found, it looks again every three seconds
//!   (`/get/data/virtual_mic_status`), so a cable installed meanwhile is found without a press.
//! - With a cable found, a test sound is played into it on a press
//!   (`/run/virtual_mic_test`), and the guide says whether it came out of the recording end.
//!   Nothing recorded is kept. The guide cannot be closed while the test runs.
//! - The download page of the cable opens in the browser; the app downloads nothing itself.
//! - While the test runs, the meter follows the level at the recording end, from the lines the
//!   core sends by itself (`/run/virtual_mic_level`, one for each 50 ms of sound). Only the
//!   lines of the test running now and of its cable are taken. Once the test has ended the
//!   meter shows its loudest level.

use std::time::{Duration, Instant};

use astarot_core::dispatch::CoreCommand;
use astarot_core::protocol::input::VirtualMicTestRequest;
use astarot_i18n::keys::{model_downloads, virtual_mic as text};
use astarot_i18n::{Key, tr};
use astarot_platform::UrlOpener;
use cpui::accesskit::Role;
use cpui::{FontWeight, Rect, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, dialog, focus_when_shown, progress, status_readout};
use serde_json::Value;

use crate::core_link::{CoreLink, Push, RequestSlot};

/// The line the core sends for each block of sound while a test runs.
const LEVEL_LINE: &str = "/run/virtual_mic_level";

/// The cable's own download page. It is in the allow-list of links the app may open.
pub const VB_CABLE_URL: &str = "https://vb-audio.com/Cable/";
/// How often the cables are looked for while the guide is open and none is found.
pub const REDETECT_EVERY: Duration = Duration::from_millis(3000);
/// MME cuts device names at this many characters.
const MME_NAME_LIMIT: usize = 31;
/// The quietest level the meter shows, in dBFS (`METER_FLOOR_DBFS` of the core).
const METER_FLOOR_DBFS: f64 = -60.0;
pub(crate) const GUIDE_DIALOG: &str = "virtual-mic-guide";
/// The refusals of a test that have words of their own.
const CHECK_ERRORS: [&str; 6] = [
    "virtual_mic_voice_muted",
    "virtual_mic_recording_unavailable",
    "virtual_mic_playback_unavailable",
    "virtual_mic_missing",
    "virtual_mic_check_busy",
    "audio_devices_unavailable",
];

/// The device name inside a backend identity (`["host", "name"]`), or the text itself.
fn device_name(identity: &str) -> String {
    match serde_json::from_str::<Value>(identity) {
        Ok(Value::Array(parts)) if parts.len() == 2 => parts[1].as_str().map_or_else(|| identity.to_owned(), str::to_owned),
        _ => identity.to_owned(),
    }
}

/// Whether two names or identities are one device, whichever host lists them: the same name, or
/// a name cut at MME's limit that the other one begins with.
pub fn same_output(first: &str, second: &str) -> bool {
    let (one, other) = (device_name(first), device_name(second));
    let (short, long) = if other.chars().count() < one.chars().count() { (&other, &one) } else { (&one, &other) };
    short == long || (short.chars().count() == MME_NAME_LIMIT && long.starts_with(short.as_str()))
}

/// A virtual cable: its two ends, and the names they are shown under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cable {
    pub playback: String,
    pub recording: String,
    pub playback_label: String,
    pub recording_label: String,
}

/// What the core says of the virtual cables (`/get/data/virtual_mic_status`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MicStatus {
    /// Whether this PC is one where a cable is needed and can be checked (Windows).
    pub supported: bool,
    pub cables: Vec<Cable>,
    /// Whether the list of audio devices could not be read.
    pub list_failed: bool,
    pub tts_output: Option<String>,
    pub tts_output_is_cable: bool,
}

impl MicStatus {
    pub fn parse(value: &Value) -> Option<Self> {
        let supported = value.get("supported")?.as_bool()?;
        let field = |cable: &Value, name: &str| cable.get(name).and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned);
        let cables = value
            .get("cables")?
            .as_array()?
            .iter()
            .map(|cable| {
                Some(Cable {
                    playback: field(cable, "playback")?,
                    recording: field(cable, "recording")?,
                    playback_label: field(cable, "playback_label")?,
                    recording_label: field(cable, "recording_label")?,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            supported,
            cables,
            list_failed: value.get("error").and_then(Value::as_str).is_some_and(|error| !error.is_empty()),
            tts_output: value.get("tts_output").and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_owned),
            tts_output_is_cable: value.get("tts_output_is_cable").and_then(Value::as_bool) == Some(true),
        })
    }

    /// Which cable to check: the one text to speech already plays into, or else the first found.
    pub fn preferred(&self) -> Option<&Cable> {
        let output = self.tts_output.as_deref().filter(|_| self.tts_output_is_cable);
        output.and_then(|output| self.cables.iter().find(|cable| same_output(&cable.playback, output))).or(self.cables.first())
    }

    /// Whether text to speech plays into `cable`, and not only into some cable.
    pub fn output_is(&self, cable: &Cable) -> bool {
        self.tts_output_is_cable && self.tts_output.as_deref().is_some_and(|output| same_output(&cable.playback, output))
    }
}

/// What a finished test found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CheckResult {
    /// Whether the test sound came out of the recording end.
    pub heard: bool,
    /// Whether Stop speech or Mute ended the test.
    pub stopped: bool,
    pub peak_dbfs: Option<f64>,
}

impl CheckResult {
    /// The loudest level of the test on the meter, 0 to 1.
    pub fn level(&self) -> f32 {
        self.peak_dbfs.filter(|peak| peak.is_finite()).map_or(0.0, |peak| ((peak - METER_FLOOR_DBFS) / -METER_FLOOR_DBFS).clamp(0.0, 1.0) as f32)
    }
}

/// The test of a cable.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Check {
    #[default]
    Idle,
    Running,
    Done(CheckResult),
    /// The core refused the test, with its code.
    Failed(String),
}

/// The guide over a [`CoreLink`].
#[derive(Default)]
pub struct VirtualMic {
    status: Option<MicStatus>,
    status_read: RequestSlot,
    asked: Option<Instant>,
    open: bool,
    /// The cable chosen to check, by its playback end, where there are several.
    chosen: Option<String>,
    check: Check,
    check_request: RequestSlot,
    /// The cable the test was started on, by its playback end: what the test found is shown
    /// for that cable only.
    checked: Option<String>,
    /// The level at the recording end while the test runs, 0 to 1; none before its first line
    /// and once the test has ended.
    live_level: Option<f32>,
    /// The number of the last line of the core's that was read for the level.
    level_seq: u64,
    /// Whether the cable's download page could not be opened.
    link_failed: bool,
    was_ready: bool,
    /// Whether the guide offers the way to the setting where the text to speech output is
    /// chosen. Off until the settings have that item: the button would lead to a page that
    /// cannot change it. Its host turns it on with [`Self::offer_output_setting`].
    offers_output_setting: bool,
}

/// What a press on the guide asks of its host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideAction {
    /// Open the text to speech settings, where the output device is chosen.
    OpenTtsSettings,
}

impl VirtualMic {
    pub fn new() -> Self {
        Self::default()
    }

    /// Shows or hides the button that opens the text to speech settings while the output is
    /// not on the cable. Hidden by default; to be turned on by the host once those settings
    /// have the item that chooses the output device.
    pub fn offer_output_setting(&mut self, offered: bool) {
        self.offers_output_setting = offered;
    }

    pub fn status(&self) -> Option<&MicStatus> {
        self.status.as_ref()
    }

    pub fn check(&self) -> &Check {
        &self.check
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether the test sound plays now: Stop speech can end it.
    pub fn is_checking(&self) -> bool {
        self.check == Check::Running
    }

    /// The cable the guide checks: the one chosen, or the preferred one.
    pub fn cable(&self) -> Option<&Cable> {
        let status = self.status.as_ref()?;
        self.chosen.as_deref().and_then(|chosen| status.cables.iter().find(|cable| cable.playback == chosen)).or_else(|| status.preferred())
    }

    /// Once a frame while the row or the guide is shown: reads the cables once, again every
    /// three seconds while the guide is open and none is found, and takes the test's answer.
    /// Plays nothing. Returns how long until the next look is due, while one is.
    pub fn poll(&mut self, link: &CoreLink, now: Instant) -> Option<Duration> {
        let ready = link.is_ready();
        if ready != self.was_ready {
            *self = Self { was_ready: ready, offers_output_setting: self.offers_output_setting, ..Self::default() };
        }
        if !ready {
            return None;
        }
        if let Some(reply) = self.status_read.poll(link)
            && let Ok(status) = reply.outcome
        {
            let found_before = self.status.as_ref().is_some_and(|status| !status.cables.is_empty());
            self.status = MicStatus::parse(&status).or(self.status.take());
            let found = self.status.as_ref().is_some_and(|status| !status.cables.is_empty());
            // Just found: the list may hold more than the look that found it (the saved output).
            if self.open && found && !found_before {
                self.asked = None;
            }
        }
        // The level of the test running now, before its answer is taken: the lines that came
        // with the answer are the last of that test, and say nothing after it.
        if self.is_checking() {
            self.take_levels(&link.pushes_since(self.level_seq));
        }
        if let Some(reply) = self.check_request.poll(link) {
            self.live_level = None;
            self.check = match reply.outcome {
                Ok(result) => match (result.get("heard").and_then(Value::as_bool), result.get("stopped").and_then(Value::as_bool)) {
                    (Some(heard), Some(stopped)) => {
                        Check::Done(CheckResult { heard, stopped, peak_dbfs: result.get("peak_dbfs").and_then(Value::as_f64) })
                    }
                    _ => Check::Failed("other".to_owned()),
                },
                Err(error) => Check::Failed(error.error_code().unwrap_or("other").to_owned()),
            };
        }
        // A test whose request is gone without an answer (the link was replaced under it) has
        // ended: said as a failure, so that the test can be run again and the guide closed.
        if self.check == Check::Running && !self.check_request.is_pending() {
            self.check = Check::Failed("other".to_owned());
            self.live_level = None;
        }
        let searching = self.open && self.status.as_ref().is_none_or(|status| status.cables.is_empty());
        let due = match self.asked {
            None => true,
            Some(asked) => searching && now.saturating_duration_since(asked) >= REDETECT_EVERY,
        };
        if due && !self.status_read.is_pending() {
            self.asked = Some(now);
            self.status_read.send_command(link, CoreCommand::GetVirtualMicStatus);
        }
        if self.is_checking() {
            // The test's answer and its level lines wake the screen; a frame now and then
            // keeps the bar moving before the first line.
            return Some(Duration::from_millis(100));
        }
        searching.then(|| self.asked.map_or(Duration::ZERO, |asked| (asked + REDETECT_EVERY).saturating_duration_since(now)))
    }

    /// Takes the level out of the lines the core sent since the last look: the newest line of
    /// the cable under test. Lines of anything else are passed over.
    fn take_levels(&mut self, pushes: &[Push]) {
        for push in pushes {
            self.level_seq = self.level_seq.max(push.seq);
            if push.endpoint != LEVEL_LINE || push.status != 200 {
                continue;
            }
            let of_this_test = push.result.get("playback").and_then(Value::as_str) == self.checked.as_deref();
            if let Some(level) = push.result.get("level").and_then(Value::as_f64).filter(|level| of_this_test && level.is_finite()) {
                self.live_level = Some(level.clamp(0.0, 1.0) as f32);
            }
        }
    }

    /// The level the meter shows while the test runs; none before the first line.
    pub fn live_level(&self) -> Option<f32> {
        self.live_level.filter(|_| self.is_checking())
    }

    /// What the test found, for the cable shown now: nothing of a test that was run on another
    /// cable, as when the one it ran on is no longer in the list.
    fn shown_check(&self) -> Check {
        let shown = self.cable().map(|cable| cable.playback.as_str());
        match &self.checked {
            Some(checked) if self.check != Check::Running && shown != Some(checked.as_str()) => Check::Idle,
            _ => self.check.clone(),
        }
    }

    /// Opens the guide. The cables are looked for again at once.
    pub fn open_guide(&mut self, ui: &mut Ui<'_>) {
        self.open = true;
        self.asked = None;
        self.link_failed = false;
        ui.open_dialog(GUIDE_DIALOG);
    }

    /// Plays the test sound into the cable shown. True when the test was started.
    pub fn start_check(&mut self, link: &CoreLink) -> bool {
        let Some(playback) = self.cable().map(|cable| cable.playback.clone()) else { return false };
        if self.is_checking() || !link.is_ready() {
            return false;
        }
        self.check = Check::Running;
        // Only the lines from here on are this test's: an earlier test's are passed over.
        self.live_level = None;
        self.level_seq = link.push_seq();
        // The cable is held from here on: a list read meanwhile may prefer another one, and
        // the test's answer is about this one.
        self.chosen = Some(playback.clone());
        self.checked = Some(playback.clone());
        self.check_request.send_command(
            link,
            CoreCommand::RunVirtualMicTest(VirtualMicTestRequest { playback: Some(playback) }),
        );
        true
    }

    /// Takes the core's status as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, status: MicStatus, check: Check) {
        self.status = Some(status);
        self.asked = Some(Instant::now());
        self.check = check;
    }

    /// Takes lines as the core would send them while a test runs on `playback`, for a screen
    /// drawn without a core.
    #[doc(hidden)]
    pub fn hear_for_test(&mut self, playback: &str, pushes: &[Push]) {
        self.check = Check::Running;
        self.checked = Some(playback.to_owned());
        self.take_levels(pushes);
    }

    /// The row's content in the settings: what the guide is for now, and the button that opens
    /// it. Draws nothing where no cable is needed. Returns whether the button has the keyboard.
    pub fn show_entry(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme) -> bool {
        let found = self.status.as_ref().is_some_and(|status| !status.cables.is_empty());
        let mut focused = false;
        segal_cpui::view!(ui, theme, {
            <col class="w-full gap-xs">
                {
                    let words = if found { text::entry::FOUND } else { text::entry::MISSING };
                    segal_cpui::view!(ui, theme, {
                        <text class="text-description text-muted">{words.to_string()}</text>
                    });
                    let button = ui.row().w_fill().justify_end().children(|ui| {
                        ui.button(tr!(text::entry::OPEN)).small().outline().response()
                    });
                    focused = button.focused();
                    if button.clicked() {
                        self.open_guide(ui);
                    }
                }
            </col>
        });
        focused
    }

    /// Whether the guide's row is shown: only where a cable is needed and can be checked.
    pub fn is_supported(&self) -> bool {
        self.status.as_ref().is_some_and(|status| status.supported)
    }

    /// Draws the guide while it is open. `link` carries the test to the core; `urls` opens the
    /// cable's download page.
    pub fn show_guide(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: Option<&CoreLink>, urls: &dyn UrlOpener) -> Option<GuideAction> {
        if !self.open {
            return None;
        }
        let running = self.is_checking();
        if !ui.is_dialog_open(GUIDE_DIALOG) {
            if running {
                // Not while the test runs: its late answer would be taken for a later test's.
                ui.open_dialog(GUIDE_DIALOG);
            } else {
                self.close();
                return None;
            }
        }
        let status = self.status.clone().unwrap_or_default();
        let cable = self.cable().cloned();
        let small = theme.typography.description;
        let quiet = theme.palette.secondary_text;
        let (mut close, mut open_page, mut start, mut open_tts) = (false, false, false, false);
        let mut chosen = cable.as_ref().map(|cable| cable.playback.clone()).unwrap_or_default();
        let before = chosen.clone();
        let check = self.shown_check();
        let live_level = self.live_level();
        let link_failed = self.link_failed;
        let title = if cable.is_none() { text::install::GUIDE_TITLE } else { text::TITLE }.to_string();
        dialog(ui, theme, GUIDE_DIALOG, &title, |ui| {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-sm">
                    {
                        ui.text(tr!(text::PURPOSE)).w_fill().text_size(small);
                        ui.text(tr!(text::NOT_NEEDED)).text_size(small);
                        let Some(cable) = &cable else {
                            use cpui::IconName;
                            use text::install as guide;
                            let p = theme.palette;
                            let gap = theme.spacing.small;
                            let looking = if status.list_failed { guide::LIST_ERROR } else { guide::SEARCHING };
                            let ink = if status.list_failed { p.state_warning } else { p.primary };
                            ui.row().w_fill().items_center().gap(gap).p(gap).rounded(theme.radii.control)
                                .bg(segal_cpui::tint_over(ink.alpha(0.1), p.surface)).border(1., ink.alpha(0.45)).children(|ui| {
                                    ui.icon(if status.list_failed { IconName::Warning } else { IconName::Locate }).size(small).text_color(ink);
                                    ui.text(looking.to_string()).w_fill().text_size(small).text_color(ink).aria_role(Role::Status);
                                });
                            let wide = ui.available_width() >= 438. * theme.ui_scaling_percent as f32 / 100.;
                            let steps = if wide { ui.row().items_stretch() } else { ui.column() };
                            steps.w_fill().gap(theme.spacing.xsmall).children(|ui| {
                                for (icon, color, title, literal, detail) in [
                                    (IconName::ArrowDown, p.primary, guide::ZIP_TITLE, "", guide::ZIP_DETAIL),
                                    (IconName::ShieldCheck, p.state_warning, guide::ADMIN_TITLE, "VBCABLE_Setup_x64.exe", guide::ADMIN_DETAIL),
                                    (IconName::Refresh, p.success, guide::DRIVER_TITLE, "Install Driver", guide::DRIVER_DETAIL),
                                ] {
                                    if !literal.is_empty() && wide {
                                        ui.column().justify_center().children(|ui| { ui.icon(IconName::ChevronRight).size(small).text_color(quiet); });
                                    }
                                    ui.column().w_fill().items_center().p(theme.spacing.xsmall).gap(theme.spacing.xsmall)
                                        .bg(p.surface).rounded(theme.radii.control).border(1., p.border).children(|ui| {
                                            ui.icon(icon).size(theme.typography.title).text_color(color);
                                            ui.text(title.to_string()).w_fill().text_align(cpui::Align::Center).text_size(small).font_weight(FontWeight::SEMIBOLD);
                                            if !literal.is_empty() {
                                                ui.text(literal).mono().w_fill().text_align(cpui::Align::Center).text_size(small * 0.9).selectable();
                                            }
                                            ui.text(detail.to_string()).w_fill().text_size(small).text_align(cpui::Align::Center);
                                        });
                                }
                            });
                            ui.text(format!("{} {}", guide::THIRD_PARTY, guide::EARLY)).w_fill().text_size(small).text_color(quiet);
                            if link_failed {
                                segal_cpui::view!(ui, theme, {
                                    <status_readout tone={ReadoutTone::Failed} message={&tr!(model_downloads::LINK_ERROR).to_string()} />
                                });
                                // i18n-exempt: a URL to copy
                                ui.text(VB_CABLE_URL).mono().text_size(small).selectable();
                            }
                            ui.flow().w_fill().gap(theme.spacing.small).justify_end().children(|ui| {
                                close = ui.button(tr!(text::CLOSE)).outline().clicked();
                                let page = ui.button(tr!(text::install::OPEN_PAGE)).icon_end(IconName::ExternalLink).primary().response();
                                focus_when_shown(ui, &page);
                                open_page = page.clicked();
                            });
                            return;
                        };
                        let (playback, recording) = (&cable.playback_label, &cable.recording_label);

                        let p = theme.palette;
                        let gap = theme.spacing.small;
                        let on_cable = status.output_is(cable);
                        let adjust = !on_cable && self.offers_output_setting;
                        if status.cables.len() > 1 {
                            let options: Vec<(String, String)> =
                                status.cables.iter().map(|cable| (cable.playback.clone(), cable.playback_label.clone())).collect();
                            ui.select(&mut chosen, &options).w_fill().disabled(running).aria_label(tr!(text::found::CHOOSE));
                        }
                        signal_path(ui, theme, playback, recording, on_cable);
                        ui.column().w_fill().p(gap).gap(theme.spacing.xsmall).rounded(theme.radii.control)
                            .bg(segal_cpui::tint_over(p.primary.alpha(0.08), p.surface)).border(1., p.primary.alpha(0.4)).children(|ui| {
                            step(ui, theme, 1, text::found::ROUTE_SETUP);
                            let output = if on_cable {
                                tr!(text::found::OUTPUT_SET, playback = playback).to_string()
                            } else {
                                tr!(text::found::OUTPUT_UNSET, playback = playback).to_string()
                            };
                            ui.text(output).w_fill().text_size(small);
                            if adjust {
                                let open = ui.button(tr!(text::found::OPEN_TTS)).small().primary().disabled(running).response();
                                focus_when_shown(ui, &open);
                                open_tts = open.clicked();
                            }
                        });

                        step(ui, theme, 2, text::test::HEADING);
                        segal_cpui::view!(ui, theme, {
                            <row class="w-full gap-xs">
                                {
                                    ui.icon(cpui::IconName::Warning).size(small).text_color(p.state_warning);
                                    ui.text(tr!(text::test::HEARD_BY_OTHERS)).w_fill().text_size(small).text_color(p.state_warning);
                                }
                            </row>
                            <row class="w-full gap-sm items-center">
                                {
                                    let words = if running { text::test::RUNNING } else { text::test::START };
                                    let play = ui.button(words.to_string()).icon(cpui::IconName::Play).small()
                                        .when(on_cable, |b| b.primary()).when(!on_cable, |b| b.outline())
                                        .disabled(running).response();
                                    segal_cpui::tooltip(ui, theme, &play, tr!(text::test::WHAT, playback = playback, recording = recording).to_string());
                                    if !adjust { focus_when_shown(ui, &play); }
                                    start = play.clicked();
                                    let meter = tr!(text::test::METER, recording = recording).to_string();
                                    match &check {
                                        // The level as it is now; before the first line, that the test runs.
                                        Check::Running => match live_level {
                                            Some(level) => level_meter(ui, theme, &meter, level),
                                            None => {
                                                progress(ui, theme, ReadoutTone::Info, &meter, None);
                                            }
                                        },
                                        Check::Done(result) => level_meter(ui, theme, &meter, result.level()),
                                        _ => level_meter(ui, theme, &meter, 0.0),
                                    }
                                    if matches!(check, Check::Idle) {
                                        ui.text(text::found::ROUTE_IDLE.to_string()).text_size(small).text_color(quiet);
                                    }
                                }
                            </row>
                        });
                        check_outcome(ui, theme, &check, playback, recording);

                        step(ui, theme, 3, text::vrchat::HEADING);
                        ui.text(tr!(text::vrchat::SELECT, recording = recording)).text_size(small);
                        ui.text(tr!(text::vrchat::CONFIRM)).text_size(small);
                        segal_cpui::view!(ui, theme, {
                            <row class="w-full justify-end">
                                {
                                    close = ui.button(tr!(text::DONE)).outline().disabled(running).clicked();
                                }
                            </row>
                        });
                    }
                </col>
            });
        });
        // Escape closes the dialog inside its own drawing. Not while the test runs: its answer
        // would come to a guide that is closed, and be dropped unseen.
        if running && !ui.is_dialog_open(GUIDE_DIALOG) {
            ui.open_dialog(GUIDE_DIALOG);
        }
        if chosen != before && !running {
            // Another cable: what the test found of the one before says nothing of it.
            self.chosen = Some(chosen);
            self.check = Check::Idle;
        }
        if open_page {
            self.link_failed = urls.open(VB_CABLE_URL).is_err();
        }
        if start && let Some(link) = link {
            self.start_check(link);
        }
        if open_tts && !running {
            self.close();
            ui.close_dialog(GUIDE_DIALOG);
            return Some(GuideAction::OpenTtsSettings);
        }
        if close && !running {
            self.close();
            ui.close_dialog(GUIDE_DIALOG);
        }
        None
    }

    fn close(&mut self) {
        self.open = false;
        self.chosen = None;
        self.link_failed = false;
        // What the test found belongs to the cable it was run on: the guide opens again on the
        // preferred cable, which may be another one.
        self.check = Check::Idle;
        self.checked = None;
        self.live_level = None;
    }
}

fn step(ui: &mut Ui<'_>, theme: &SegalTheme, number: u8, label: Key) {
    segal_cpui::view!(ui, theme, {
        <row class="w-full items-center gap-sm">
            {
                ui.row().px(5).rounded(theme.typography.body).border(1., theme.palette.border).children(|ui| {
                    segal_cpui::view!(ui, theme, {
                        <text class="text-description">{number.to_string()}</text>
                    });
                });
                segal_cpui::view!(ui, theme, {
                    <heading class="w-full text-body font-semibold">{label.to_string()}</heading>
                });
            }
        </row>
    });
}

fn signal_path(ui: &mut Ui<'_>, theme: &SegalTheme, playback: &str, recording: &str, matched: bool) {
    use text::found as route;
    let p = theme.palette;
    let small = theme.typography.description;
    let wide = ui.available_width() >= 430. * theme.ui_scaling_percent as f32 / 100.;
    ui.column().w_fill().p(theme.spacing.small).gap(4).rounded(theme.radii.control).bg(p.canvas).children(|ui| {
        ui.flow().w_fill().justify_center().gap(theme.spacing.small).children(|ui| {
            if !matched { ui.text(route::ROUTE_MISMATCH.to_string()).text_color(p.state_warning).text_size(small); }
            ui.text(route::ROUTE_CABLE.to_string()).text_color(p.success).text_size(small);
        });
        let path = if wide { ui.row().items_center() } else { ui.column().items_center() };
        path.w_fill().gap(3).children(|ui| {
            for (index, (name, value)) in [
                ("ASTAROT".to_string(), route::ROUTE_OUT.to_string()),
                (route::PLAYBACK.to_string(), playback.to_owned()),
                (route::RECORDING.to_string(), recording.to_owned()),
                ("VRChat".to_string(), route::ROUTE_IN.to_string()),
            ].into_iter().enumerate() {
                if index == 1 && !matched {
                    ui.canvas(32., 16.).paint(|draw| {
                        for x in [0., 5., 24., 29.] {
                            draw.line((x,8.),(x+3.,8.),1.5,p.state_warning);
                        }
                        draw.line((12.,4.),(20.,12.),1.5,p.state_warning);
                        draw.line((12.,12.),(20.,4.),1.5,p.state_warning);
                    });
                } else if index > 0 {
                    ui.icon(if wide { cpui::IconName::ChevronRight } else { cpui::IconName::ArrowDown }).size(small).text_color(p.secondary_text);
                }
                let cable = index == 1 || index == 2;
                ui.column().w_fill().p(4).rounded(theme.radii.small).bg(p.surface)
                    .border(1., if cable { p.success.alpha(0.45) } else { p.border }).children(|ui| {
                        ui.text(&name).w_fill().text_align(cpui::Align::Center).text_color(p.secondary_text).text_size(small);
                        ui.text(&value).w_fill().text_align(cpui::Align::Center).text_size(small).font_weight(FontWeight::SEMIBOLD);
                    });
            }
        });
    });
}

/// What the test found, in words: that it reached the recording end, that it did not and what
/// to check, that it was stopped, or why it could not run.
fn check_outcome(ui: &mut Ui<'_>, theme: &SegalTheme, check: &Check, playback: &str, recording: &str) {
    let small = theme.typography.description;
    match check {
        Check::Idle | Check::Running => {}
        Check::Failed(code) => {
            let known = if CHECK_ERRORS.contains(&code.as_str()) { code.as_str() } else { "other" };
            let words = Key::find(&format!("virtual_mic.test.error.{known}")).map_or_else(String::new, |key| {
                let mut message = key.message();
                for variable in key.variables() {
                    message = message.arg(*variable, if *variable == "playback" { playback.to_owned() } else { recording.to_owned() });
                }
                message.to_string()
            });
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Failed} message={&words} />
            });
        }
        Check::Done(result) if result.stopped => status_readout(ui, theme, ReadoutTone::Info, &tr!(text::test::STOPPED).to_string()),
        Check::Done(result) if result.heard => {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Active} message={&tr!(text::test::HEARD, recording = recording).to_string()} />
            });
        }
        Check::Done(_) => {
            segal_cpui::view!(ui, theme, {
                <status_readout tone={ReadoutTone::Failed} message={&tr!(text::test::NOT_HEARD, recording = recording).to_string()} />
            });
            ui.text(tr!(text::test::HINT_VOLUME, playback = playback, recording = recording)).text_size(small);
            ui.text(tr!(text::test::HINT_RESTART)).text_size(small);
        }
    }
}

/// The level of the recording end, 0 to 1, as a meter assistive technology reads in percent.
fn level_meter(ui: &mut Ui<'_>, theme: &SegalTheme, label: &str, level: f32) {
    const HEIGHT: f32 = 6.0;
    let (track, fill) = (theme.palette.track, theme.palette.state_active);
    let level = level.clamp(0.0, 1.0);
    ui.canvas(cpui::Sizing::FILL, HEIGHT)
        .rounded(HEIGHT / 2.0)
        .aria_role(Role::Meter)
        .aria_label(label)
        .aria_range(f64::from((level * 100.0).round()), 0.0, 100.0)
        .paint(|painter| {
            let (width, _) = painter.size();
            let pitch = width / 18.;
            for i in 0..18 {
                let color = if (i as f32) < level * 18. { fill } else { track };
                painter.rounded(Rect::new(i as f32 * pitch, 0., (pitch * 0.8).max(0.), HEIGHT), 2., color);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cable(playback: &str) -> Value {
        json!({ "playback": playback, "recording": "CABLE Output", "playback_label": playback, "recording_label": "CABLE Output" })
    }

    #[test]
    fn a_name_cut_short_by_mme_is_the_same_device() {
        assert!(same_output("CABLE Input (VB-Audio Virtual Cable)", "CABLE Input (VB-Audio Virtual Cable)"));
        // 31 characters, as MME cuts it, against the whole name under another host.
        assert!(same_output("[\"MME\", \"CABLE Input (VB-Audio Virtual C\"]", "[\"Windows WASAPI\", \"CABLE Input (VB-Audio Virtual Cable)\"]"));
        assert!(!same_output("CABLE Input", "CABLE Input (VB-Audio Virtual Cable)"), "a shorter name that is not MME's cut is another device");
        assert!(!same_output("CABLE-A Input", "CABLE-B Input"));
    }

    #[test]
    fn the_cable_to_check_is_the_one_speech_plays_into_or_else_the_first() {
        let status = MicStatus::parse(&json!({
            "supported": true, "cables": [cable("CABLE-A Input"), cable("CABLE-B Input")],
            "error": null, "tts_output": "[\"MME\", \"CABLE-B Input\"]", "tts_output_is_cable": true,
        }))
        .expect("a status");
        let preferred = status.preferred().expect("a cable");
        assert_eq!(preferred.playback, "CABLE-B Input");
        assert!(status.output_is(preferred));
        assert!(!status.output_is(&status.cables[0]), "speech plays into the other cable, not into this one");

        let unset = MicStatus { tts_output: Some("Speakers".into()), tts_output_is_cable: false, ..status.clone() };
        assert_eq!(unset.preferred().map(|cable| cable.playback.as_str()), Some("CABLE-A Input"));
        assert!(!unset.output_is(&unset.cables[0]));
        assert_eq!(MicStatus::default().preferred(), None);
    }

    #[test]
    fn what_a_test_found_is_shown_only_for_the_cable_it_ran_on() {
        let status = |cables: Value| MicStatus::parse(&json!({ "supported": true, "cables": cables, "error": null, "tts_output": null, "tts_output_is_cable": false })).expect("a status");
        let heard = Check::Done(CheckResult { heard: true, stopped: false, peak_dbfs: Some(-6.0) });
        let mut guide = VirtualMic { status: Some(status(json!([cable("CABLE-A Input"), cable("CABLE-B Input")]))), ..VirtualMic::default() };
        // As a test started on A leaves it: A is held, also when a later list prefers another.
        guide.chosen = Some("CABLE-A Input".into());
        guide.checked = Some("CABLE-A Input".into());
        guide.check = heard.clone();
        guide.status = Some(status(json!([cable("CABLE-B Input"), cable("CABLE-A Input")])));
        assert_eq!(guide.cable().map(|cable| cable.playback.as_str()), Some("CABLE-A Input"));
        assert_eq!(guide.shown_check(), heard);
        // A is gone from the list: B is shown, and nothing is said of A's test under B's name.
        guide.status = Some(status(json!([cable("CABLE-B Input")])));
        assert_eq!(guide.cable().map(|cable| cable.playback.as_str()), Some("CABLE-B Input"));
        assert_eq!(guide.shown_check(), Check::Idle);
        // While the test runs it is shown as running whatever the list says.
        guide.check = Check::Running;
        assert_eq!(guide.shown_check(), Check::Running);
    }

    #[test]
    fn a_status_that_does_not_fit_is_not_taken() {
        assert_eq!(MicStatus::parse(&json!({ "supported": true })), None);
        assert_eq!(MicStatus::parse(&json!({ "supported": true, "cables": [{ "playback": "x" }] })), None, "a cable without both ends");
        let none = MicStatus::parse(&json!({ "supported": false, "cables": [], "error": "audio_devices_unavailable" })).expect("a status");
        assert!(!none.supported && none.list_failed);
    }

    #[test]
    fn the_meter_shows_the_loudest_level_of_the_test() {
        let level = |peak: Option<f64>| CheckResult { heard: true, stopped: false, peak_dbfs: peak }.level();
        assert_eq!(level(Some(0.0)), 1.0);
        assert_eq!(level(Some(-30.0)), 0.5);
        assert_eq!(level(Some(-90.0)), 0.0);
        assert_eq!(level(None), 0.0);
        assert_eq!(level(Some(f64::NEG_INFINITY)), 0.0);
    }
}
