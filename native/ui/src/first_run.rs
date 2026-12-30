//! The first-run setup: where and what the app is used for, and what each step still needs.
//!
//! Readiness and onboarding progress are evaluated outside this dialog in
//! [`crate::setup_progress`], backed exclusively by the core's `/get/data/feature_readiness`
//! payload plus existing device, VRChat presence (5 s), and caption state sources.
//!
//! - It opens by itself once on a new install while `FIRST_RUN_SETUP_AUTO_OPEN` is on, once the
//!   core is ready and the usage data notice is settled. Opening it turns that flag off.
//! - Step 1 saves the UI language, environment, and uses as they are chosen. One unticked checkbox
//!   offers display defaults; "Next" applies them only when ticked.
//! - Step 2 renders the checklist steps the uses need (of Models, Device, VRChat, Captions and
//!   start) from [`SetupProgress`], with direct buttons to each page and the control panel. It
//!   downloads nothing itself; each page asks for consent with license and size.
//! - "Later" and Escape close it without ending the suggestion; "End setup guide" sets
//!   `FIRST_RUN_SETUP_PENDING = false`. It can always be reopened from the foot of the settings
//!   menu, or via the return button after visiting a setup page.

use astarot_core::config::{Config, keys};
use astarot_core::controller::messages::plan::Project;
use astarot_core::controller::messages::plan::free_graph::GraphNode;
use astarot_i18n::keys::config_page::page_link;
use astarot_i18n::keys::cpui::first_run as own_text;
use astarot_i18n::keys::cpui::{mic_guide, safeguard};
use astarot_i18n::keys::first_run_setup as text;
use astarot_i18n::keys::node_graph::settings as node_text;
use astarot_i18n::tr;
use cpui::accesskit::Role;
use cpui::{Font, FontWeight, Rect, Style, Ui};
use segal_cpui::{ReadoutTone, SegalTheme, dialog, focus_when_shown, separator};
use serde_json::{Value, json};

use astarot_core::dispatch::{CoreCommand, CoreSwitch};
use astarot_core::protocol::input::{DesktopCaptions, FromRequest, UiLanguageInput};
use crate::appearance_page::LANGUAGES;
use crate::core_link::{CoreLink, RequestSlot};
use crate::feature_switches::Feature;
use crate::node_graph::search::{open_node_button, outline_button_in_room};
use crate::settings_frame::{PageId, block};
use crate::settings_frame::usage::{Environment, Purpose, picked_purposes, save_environment, save_purposes, toggle_purpose};
pub use crate::setup_progress::{Focus, focus_of};
use crate::setup_progress::{FeatureProgress, SetupProgress, SetupStep, SetupStepId, Speaker, StepDetail, StepStatus};

pub(crate) const SETUP_DIALOG: &str = "first-run-setup";
/// What "larger text" sets, at least: the desktop captions' size and opacity, the window's size.
pub const LARGER_TEXT_FONT_SIZE: u64 = 36;
pub const LARGER_TEXT_OPACITY: f64 = 0.8;
pub const LARGER_TEXT_UI_SCALING: i64 = 120;

/// The step the setup shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Step {
    /// The language and the uses.
    #[default]
    Uses,
    /// Checklist of models, device, VRChat, and captions.
    Prepare,
}

/// A display setting the first step may offer (`displayDefaults`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayDefault {
    DesktopCaptions,
    VrCaptions,
    LargerText,
}

/// The display settings offered for the place and the uses chosen: only those that would change
/// something. `desktop_captions` is whether the desktop captions are on now, where this PC can
/// show them; `None` where it cannot, and then they are not offered.
pub fn display_defaults(config: &Config, desktop_captions: Option<bool>) -> Vec<DisplayDefault> {
    let environment = Environment::from_saved(&config.read(keys::USAGE_ENVIRONMENT));
    let picked = picked_purposes(&config.read(keys::USAGE_PRESETS));
    let desktop = environment != Environment::Vr;
    let vr = environment != Environment::Desktop;
    let mut offered = Vec::new();
    if desktop && desktop_captions == Some(false) {
        offered.push(DisplayDefault::DesktopCaptions);
    }
    let vr_captions: bool = config.read(keys::OVERLAY_SMALL_LOG);
    if vr && !vr_captions {
        offered.push(DisplayDefault::VrCaptions);
    }
    if picked.as_deref().is_some_and(|picked| picked.contains(&Purpose::Accessibility)) {
        let scaling: i64 = config.read(keys::UI_SCALING);
        let look = config.read_json(keys::OVERLAY_DESKTOP_SETTINGS);
        let size = look.get("font_size").and_then(Value::as_u64);
        let opacity = look.get("opacity").and_then(Value::as_f64);
        let smaller = scaling < LARGER_TEXT_UI_SCALING
            || (desktop && (size.is_some_and(|size| size < LARGER_TEXT_FONT_SIZE) || opacity.is_some_and(|opacity| opacity < LARGER_TEXT_OPACITY)));
        if smaller {
            offered.push(DisplayDefault::LargerText);
        }
    }
    offered
}

/// The desktop captions' look with "larger text": the size and the opacity at least those of
/// [`LARGER_TEXT_FONT_SIZE`] and [`LARGER_TEXT_OPACITY`], the rest as saved.
pub fn larger_desktop_look(saved: &Value) -> Value {
    let mut look = if saved.is_object() { saved.clone() } else { json!({}) };
    let size = look.get("font_size").and_then(Value::as_u64).unwrap_or(0).max(LARGER_TEXT_FONT_SIZE);
    let opacity = look.get("opacity").and_then(Value::as_f64).unwrap_or(0.0).max(LARGER_TEXT_OPACITY);
    look["font_size"] = json!(size);
    look["opacity"] = json!(opacity);
    look
}

/// The change the larger look sends: its size and opacity alone. The other parts go as null,
/// which the core keeps as they are when it applies it, so that a change of the captions page
/// answered meanwhile is not written back ([`crate::desktop_captions::change_of`]).
pub fn larger_desktop_change(saved: &Value) -> Value {
    let look = larger_desktop_look(saved);
    let mut change = crate::desktop_captions::change_of("font_size", look["font_size"].clone());
    change["opacity"] = look["opacity"].clone();
    change
}

/// Host-supplied environment facts used by Step 1 (`display_defaults`) and
/// [`crate::setup_progress::SetupMonitor`].
#[derive(Debug, Clone, Default)]
pub struct Found {
    /// The same normalized level as the control panel, when available.
    pub mic_level: Option<f32>,
    /// Whether the applied workflow and the send switch allow microphone text to reach chat.
    pub mic_chatbox: Option<bool>,
    /// The microphone the settings name; none when there is none.
    pub mic: Option<String>,
    /// Whether speech recognition hears a microphone of its own instead.
    pub own_mic: bool,
    pub speaker: Speaker,
    /// The nodes of the applied workflow that chose the microphone and the speaker, with it: one
    /// that is missing is chosen again there, not on the Device page.
    pub mic_node: Option<(Project, GraphNode)>,
    pub speaker_node: Option<(Project, GraphNode)>,
    /// Whether a virtual cable was found, where the virtual microphone can be looked for and its
    /// list was read.
    pub virtual_mic: Option<bool>,
    /// Whether the desktop captions are on, where this PC can show them.
    pub desktop_captions: Option<bool>,
}

/// What the host is to do after a frame of the setup.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outcome {
    /// Show the dismissed workflow card only on explicit request.
    pub restore_setup_card: bool,
    pub create_workflow: bool,
    /// Open this page: the setup was closed for it.
    pub open_page: Option<PageId>,
    /// Open this node of this workflow: the setup was closed for it.
    pub open_node: Option<(u64, String)>,
    /// Open the virtual microphone's guide: the setup was closed for it.
    pub open_virtual_mic_guide: bool,
    /// Open the control panel so the user can toggle Mic input / Listening / Translation.
    pub open_control_panel: bool,
    /// Retry reading `/get/data/feature_readiness` after a failure.
    pub retry_readiness: bool,
    /// The display settings to turn on, from "Next" with the checkbox ticked.
    pub display: Vec<DisplayDefault>,
}

/// The first-run setup over a [`CoreLink`].
#[derive(Default)]
pub struct FirstRun {
    /// Until the first press, follow the first unfinished step as readiness arrives.
    disclosure: Disclosure,
    /// `FIRST_RUN_SETUP_PENDING`: the setup is still suggested. None until the core answered.
    pending: Option<bool>,
    /// `FIRST_RUN_SETUP_AUTO_OPEN`: it still opens by itself once. None until the core answered.
    auto_open: Option<bool>,
    read_pending: RequestSlot,
    read_auto_open: RequestSlot,
    asked: bool,
    /// The write that ends the suggestion, or the one that stops it opening by itself.
    end: RequestSlot,
    stop_auto_open: RequestSlot,
    language: RequestSlot,
    /// The display settings "Next" turns on in the core: the captions in VR, the desktop
    /// captions' look.
    vr_captions: RequestSlot,
    desktop_look: RequestSlot,
    opened: bool,
    /// Whether the dialog was drawn open: one that is closed after that was closed by the user.
    shown: bool,
    step: Step,
    back_to_uses: bool,
    purpose_height: f32,
    display_ticked: bool,
    was_ready: bool,
    returning: bool,
}

impl FirstRun {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.opened
    }

    pub fn step(&self) -> Step {
        self.step
    }

    /// Whether the setup is still suggested: contextual bridges and guidance stay visible then.
    pub fn is_suggested(&self) -> bool {
        self.pending == Some(true)
    }

    /// Opens the setup at its first step, as a press does.
    pub fn open(&mut self) {
        self.opened = true;
        self.shown = false;
        self.step = Step::Uses;
        self.returning = false;
        self.back_to_uses = false;
        self.display_ticked = false;
        self.disclosure = Disclosure::Automatic;
    }

    /// Opens the setup directly at Step 2 (the checklist).
    pub fn open_checklist(&mut self) {
        self.open();
        self.step = Step::Prepare;
    }

    /// A detour to a page keeps the checklist one press away.
    pub fn return_button(&mut self, ui: &mut Ui<'_>) {
        if self.returning && ui.button(safeguard::RETURN_SETUP.to_string()).outline().clicked() {
            self.open_checklist();
        }
    }

    /// Closes the setup without writing anything ("Later", Escape, going to a page).
    pub fn close(&mut self) {
        self.opened = false;
        self.shown = false;
    }

    /// A closed window is meaningful only once both startup replies have been applied.
    #[doc(hidden)]
    pub fn startup_flags_loaded(&self) -> bool {
        self.pending.is_some() && self.auto_open.is_some()
            && !self.read_pending.is_pending() && !self.read_auto_open.is_pending()
            && !self.stop_auto_open.is_pending()
    }

    /// Takes the core's flags as given, for a screen drawn without a core.
    #[doc(hidden)]
    pub fn set_for_test(&mut self, pending: bool, auto_open: bool) {
        self.pending = Some(pending);
        self.auto_open = Some(auto_open);
        self.asked = true;
    }

    /// Once a frame: reads the two flags once the core is ready, and opens the setup by itself
    /// when it still does that and the usage data notice is settled (`notice_settled`).
    pub fn poll(&mut self, link: &CoreLink, notice_settled: bool) {
        let ready = link.is_ready();
        if ready != self.was_ready {
            // Asked again of a core that came anew; what is open stays open.
            *self = Self {
                was_ready: ready,
                returning: self.returning,
                opened: self.opened,
                shown: self.shown,
                step: self.step,
                display_ticked: self.display_ticked,
                ..Self::default()
            };
        }
        if !ready {
            return;
        }
        if let Some(reply) = self.read_pending.poll(link)
            && let Ok(value) = reply.outcome
        {
            self.pending = value.as_bool().or(self.pending);
        }
        if let Some(reply) = self.read_auto_open.poll(link)
            && let Ok(value) = reply.outcome
        {
            // A write that turned it off already stands over what was read before it.
            self.auto_open = if self.auto_open == Some(false) { Some(false) } else { value.as_bool().or(self.auto_open) };
        }
        if let Some(reply) = self.end.poll(link)
            && let Ok(value) = reply.outcome
        {
            self.pending = value.as_bool().or(self.pending);
        }
        let _ = self.stop_auto_open.poll(link);
        let _ = self.language.poll(link);
        let _ = self.vr_captions.poll(link);
        let _ = self.desktop_look.poll(link);
        if !self.asked {
            self.asked = true;
            self.read_pending.send_command(link, CoreCommand::GetFirstRunSetup);
            self.read_auto_open.send_command(link, CoreCommand::GetFirstRunSetupAutoOpen);
        }
        if self.auto_open == Some(true) && notice_settled && !self.opened && !self.read_auto_open.is_pending() {
            self.auto_open = Some(false);
            self.stop_auto_open.send_command(
                link,
                CoreCommand::SetSwitch { switch: CoreSwitch::FirstRunSetupAutoOpen, enabled: false },
            );
            self.open();
        }
        // Opened by hand before it opened by itself: that was its first showing, and it does
        // not open by itself after "Later" either. Also while its flag is still being read.
        if self.opened && self.auto_open != Some(false) && !self.stop_auto_open.is_pending() {
            self.auto_open = Some(false);
            self.stop_auto_open.send_command(
                link,
                CoreCommand::SetSwitch { switch: CoreSwitch::FirstRunSetupAutoOpen, enabled: false },
            );
        }
    }

    /// Draws the setup while it is open. `progress` is evaluated outside this dialog via
    /// [`crate::setup_progress::evaluate`].
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        config: &Config,
        link: Option<&CoreLink>,
        found: &Found,
        progress: &SetupProgress,
    ) -> Outcome {
        let mut outcome = Outcome::default();
        let open = ui.is_dialog_open(SETUP_DIALOG);
        if !self.opened {
            if open {
                ui.close_dialog(SETUP_DIALOG);
            }
            return outcome;
        }
        if !open {
            if self.shown {
                // Closed by Escape or a press outside: as "Later".
                self.close();
                return outcome;
            }
            self.shown = true;
            ui.open_dialog(SETUP_DIALOG);
        }
        let title = tr!(text::TITLE).to_string();
        let mut close = false;
        // CPUI scrolls the entire dialog if its title, choices and actions exceed the viewport.
        // Use compact actions and less padding on very short windows without shrinking the text.
        let scale = theme.ui_scaling_percent as f32 / 100.;
        let (width, height) = ui.window_size();
        // At double scale the regular panel padding can push the second action
        // onto another line even when the window is tall enough for one row.
        let tight = self.step == Step::Uses && (height < 32. + 200. * scale || width < 240. * scale);
        let mut content = ui.theme();
        let mut panel = content;
        let gap = if tight {
            panel.spacing = 2.;
            content.control_height = theme.to_settings_cpui_theme().control_height_sm;
            4.
        } else if self.step == Step::Prepare {
            theme.spacing.small
        } else {
            1.5 * theme.spacing.small
        };
        // The panel reserves two 16 px margins, two 1 px borders, 2.5 spacing
        // units per edge and two more below the title. Only the choices scroll.
        let choices_height = (height < 640. * scale).then(|| {
            height - 34. - 7. * panel.spacing - theme.typography.title * 1.5 - gap - content.control_height
        });
        ui.key(("setup-step", self.step == Step::Prepare), |ui| {
            ui.with_theme(panel, |ui| dialog(ui, theme, SETUP_DIALOG, &title, |ui| {
                ui.with_theme(cpui::Theme { tooltip: ui.theme().tooltip, ..content }, |ui| {
                    ui.column().w_fill().gap(gap).children(|ui| match self.step {
                        Step::Uses => self.show_uses(ui, theme, config, link, found, &mut outcome, &mut close, choices_height),
                        Step::Prepare => self.show_prepare(ui, theme, config, link, found, progress, &mut outcome, &mut close),
                    });
                });
            }))
        });
        let detour = outcome.open_page.is_some() || outcome.open_node.is_some() || outcome.open_virtual_mic_guide;
        if close || outcome.restore_setup_card || detour || outcome.open_control_panel {
            self.returning = detour;
            self.close();
            ui.close_dialog(SETUP_DIALOG);
        }
        outcome
    }

    #[allow(clippy::too_many_arguments)]
    fn show_uses(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, config: &Config, link: Option<&CoreLink>, found: &Found, outcome: &mut Outcome, close: &mut bool, choices_height: Option<f32>) {
        let short = choices_height.is_some() && !self.back_to_uses;
        let offers = if let Some(limit) = choices_height {
            ui.scroll().w_fill().max_h(limit.max(1.)).scrollbar(cpui::Scrollbar::Auto).scrollbar_gutter().children(|ui| {
                ui.column().w_fill().gap(1.5 * theme.spacing.small).children(|ui| {
                    self.uses_fields(ui, theme, config, link, found, outcome, short)
                })
            })
        } else {
            self.uses_fields(ui, theme, config, link, found, outcome, short)
        };

        segal_cpui::view!(ui, theme, {
            <row class="w-full items-center flex-wrap gap-sm">
                {
                    let later = ui.button(tr!(text::LATER)).ghost().response();
                    if later.clicked() {
                        *close = true;
                    }
                    ui.column().w_fill().children(|_| {});
                    let next = ui.button(tr!(text::uses::NEXT)).primary().response();
                    // On a short first page, focusing Next would scroll past the title
                    // and the language choice. Let the dialog focus its first control.
                    if !short {
                        focus_when_shown(ui, &next);
                    }
                    if next.clicked() {
                        if self.display_ticked {
                            self.turn_on(config, link, &offers);
                            outcome.display = offers.clone();
                        }
                        self.step = Step::Prepare;
                    }
                }
            </row>
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn uses_fields(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, config: &Config, link: Option<&CoreLink>, found: &Found, outcome: &mut Outcome, short: bool) -> Vec<DisplayDefault> {
        let ready = link.is_some_and(CoreLink::is_ready);
        // The language of the screen, in each language's own name: the label is in both on
        // purpose, so that it is found whichever language the screen is in.
        let saved: String = config.read(keys::UI_LANGUAGE);
        let mut language = saved.clone();
        // i18n-exempt: the label stands in both languages, as in the shipping app
        let title = "UI Language / 言語";
        section(ui, theme, Section { number: 1, title, status: None, role: Role::RadioGroup, beside: true }, |ui| {
            let off = !ready || self.language.is_pending();
            let mut initial = None;
            ui.segmented(&mut language).small().children(|group| {
                for (id, name) in LANGUAGES {
                    let radio = group.item((*id).to_owned(), name).disabled(off).response();
                    if id == LANGUAGES[0].0 { initial = Some(radio); }
                }
            });
            if short && !off && let Some(radio) = initial {
                focus_when_shown(ui, &radio);
            }
        });
        if language != saved
            && let Some(link) = link
        {
            self.language.send_command(
                link,
                CoreCommand::SetUiLanguage(Option::<UiLanguageInput>::from_request(&json!(language))),
            );
        }

        // Where the app is used.
        let saved = Environment::from_saved(&config.read(keys::USAGE_ENVIRONMENT));
        let mut environment = saved;
        let title = tr!(text::uses::ENVIRONMENT).to_string();
        section(ui, theme, Section { number: 2, title: &title, status: None, role: Role::RadioGroup, beside: false }, |ui| {
            let p = theme.palette;
            let strip = if ui.available_width() < 3.3 * theme.ui_scaling_percent as f32 { ui.column() } else { ui.row() };
            strip.w_fill().gap(theme.spacing.small).children(|ui| {
                for choice in Environment::ALL {
                    let words = choice.label().to_string();
                    let ink = if environment == choice { p.primary } else { p.secondary_text };
                    let (radio, card) = ui.column().w_fill().items_center().py(5).rounded(theme.radii.group)
                        .border(1., if environment == choice { ink } else { p.border }).bg(ink.alpha(0.08))
                        .children_with_response(|ui| {
                            ui.canvas(48., 24.).pointer_events_none().paint(|draw| {
                                if choice != Environment::Vr {
                                    let x = if choice == Environment::Both { 2. } else { 10. };
                                    draw.rounded(Rect::new(x,2.,28.,17.),3.,ink);
                                    draw.rounded(Rect::new(x+1.5,3.5,25.,14.),2.,p.surface);
                                    draw.rect(Rect::new(x+9.,20.,10.,2.),ink);
                                }
                                if choice != Environment::Desktop {
                                    let x = if choice == Environment::Both { 21. } else { 11. };
                                    draw.rounded(Rect::new(x,7.,26.,15.),5.,ink);
                                    draw.rounded(Rect::new(x+1.5,8.5,23.,12.),4.,p.surface);
                                    for lens in [8.,18.] { draw.rounded(Rect::new(x+lens-2.,12.,4.,4.),2.,ink); }
                                }
                            });
                            ui.radio(&mut environment, choice, &words).tooltip(choice.description()).response()
                        });
                    if card.clicked() { environment = choice; ui.focus(&radio); }
                    if short && !ready && choice == Environment::ALL[0] {
                        focus_when_shown(ui, &radio);
                    }
                }
            });
        });
        if environment != saved {
            save_environment(config, saved, environment);
            ui.request_repaint();
        }

        // What it is used for: the specific uses, and "everything" apart from them.
        let picked = picked_purposes(&config.read(keys::USAGE_PRESETS));
        let everything = picked.as_deref().is_none_or(|picked| picked.contains(&Purpose::All));
        let mut toggled: Option<Purpose> = None;
        let title = tr!(text::uses::PURPOSES).to_string();
        section(ui, theme, Section { number: 3, title: &title, status: None, role: Role::Group, beside: false }, |ui| {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-xs">
                    {
                        let columns = if ui.available_width() < 3.8 * theme.ui_scaling_percent as f32 { 1 } else { 2 };
                        // Measure the contents, not the stretched tiles, so a language or width change
                        // can shrink the whole grid again without clipping any of the descriptions.
                        let mut tallest = 0_f32;
                        ui.grid_cols(columns).items_stretch().gap(theme.spacing.small).gap_y(theme.spacing.xsmall).children(|ui| {
                            for &purpose in &Purpose::ALL[..4] {
                                let mut checked = !everything && picked.as_deref().is_some_and(|picked| picked.contains(&purpose));
                                let last = checked && picked.as_deref().is_some_and(|picked| picked.len() == 1);
                                let words = format!("{} — {}", purpose.label(), purpose.description());
                                use cpui::IconName;
                                let (icon, hint) = match purpose {
                                    Purpose::Translation => (IconName::Refresh, text::uses::TRANSLATE),
                                    Purpose::Nonverbal => (IconName::Keyboard, text::uses::SPEAK),
                                    Purpose::VoiceChanger => (IconName::Mic, text::uses::CHANGE),
                                    Purpose::Accessibility => (IconName::List, text::uses::READ),
                                    Purpose::All => continue,
                                };
                                let p = theme.palette;
                                let ((response, contents), tile) = ui.column().w_fill().min_h(self.purpose_height).rounded(theme.radii.group)
                                    .bg(if checked { p.primary.alpha(0.12) } else { p.surface })
                                    .border(1., if checked { p.primary } else { p.border }).children_with_response(|ui| {
                                        ui.column().w_fill().px(8).py(5).children_with_response(|ui| {
                                            let response = ui.row().items_start().w_fill().gap(5).children(|ui| {
                                                // Center the icon on the first line even when the title wraps.
                                                ui.row().h(theme.typography.body * 1.4).items_center().children(|ui| {
                                                    ui.icon(icon).size(theme.typography.body).text_color(p.secondary_text);
                                                });
                                                ui.text(purpose.label().to_string()).w_fill().font_weight(FontWeight::MEDIUM);
                                                ui.checkbox(&mut checked, "").aria_label(&words).tooltip(&words).disabled(last).response()
                                            });
                                            ui.text(hint.to_string()).w_fill().text_size(theme.typography.description).text_color(p.secondary_text);
                                            response
                                        })
                                    });
                                tallest = tallest.max(contents.rect().h);
                                let pressed = [tile, contents].iter().any(|area| area.clicked() || (area.released() && area.hovered()));
                                if !last && (response.changed() || pressed) {
                                    toggled = Some(purpose);
                                    ui.focus(&response);
                                }
                            }
                        });
                        if self.purpose_height != tallest {
                            self.purpose_height = tallest;
                            ui.request_repaint();
                        }
                        let mut all = everything;
                        let all_words = tr!(text::uses::EVERYTHING).to_string();
                        let response = wrapped_checkbox(ui, theme, &mut all, &all_words, false);
                        if response.changed() {
                            toggled = Some(Purpose::All);
                        }
                    }
                </col>
            });
        });
        if let Some(purpose) = toggled {
            let current = if everything { None } else { picked.as_deref() };
            // Unticking "everything" goes back to translation alone, as a new install has it.
            let next: Vec<Purpose> = match (purpose, everything) {
                (Purpose::All, true) => vec![Purpose::Translation],
                _ => toggle_purpose(current.or(Some(&[])), purpose),
            };
            if let Some(expected) = picked.as_deref() {
                save_purposes(config, expected, &next);
            }
            ui.request_repaint();
        }

        // The display settings the choices suggest, behind one checkbox that starts unticked.
        let offers = display_defaults(config, found.desktop_captions);
        if offers.is_empty() {
            self.display_ticked = false;
        } else {
            let separator = tr!(text::uses::LIST_SEPARATOR).to_string();
            let items: Vec<String> = offers
                .iter()
                .map(|offer| match offer {
                    DisplayDefault::DesktopCaptions => tr!(text::uses::display_default::DESKTOP_CAPTIONS).to_string(),
                    DisplayDefault::VrCaptions => tr!(text::uses::display_default::VR_CAPTIONS).to_string(),
                    DisplayDefault::LargerText => tr!(text::uses::display_default::LARGER_TEXT).to_string(),
                })
                .collect();
            let words = tr!(text::uses::DISPLAY_DEFAULTS, items = items.join(&separator)).to_string();
            wrapped_checkbox(ui, theme, &mut self.display_ticked, &words, false);
        }

        // The host saves card visibility locally, even without a core link.
        if config.read(keys::WORKFLOW_CARD_DISMISSED) {
            outcome.restore_setup_card = ui
                .button(tr!(astarot_i18n::keys::node_graph::sidebar::SHOW_SETUP))
                .small().link()
                .clicked();
        }
        offers
    }

    /// Turns on in the core what the ticked checkbox offered: the captions in VR, and the
    /// desktop captions' larger look where the app is used on the desktop. The host turns on the
    /// desktop captions and the window's size ([`Outcome::display`]).
    fn turn_on(&mut self, config: &Config, link: Option<&CoreLink>, offers: &[DisplayDefault]) {
        let Some(link) = link.filter(|link| link.is_ready()) else { return };
        if offers.contains(&DisplayDefault::VrCaptions) {
            self.vr_captions.send_command(
                link,
                CoreCommand::SetSwitch { switch: CoreSwitch::OverlaySmallLog, enabled: true },
            );
        }
        let desktop = Environment::from_saved(&config.read(keys::USAGE_ENVIRONMENT)) != Environment::Vr;
        if offers.contains(&DisplayDefault::LargerText) && desktop {
            let change = larger_desktop_change(&config.read_json(keys::OVERLAY_DESKTOP_SETTINGS));
            self.desktop_look.send_command(
                link,
                CoreCommand::SetOverlayDesktopSettings(Option::<DesktopCaptions>::from_request(&change)),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn show_prepare(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        config: &Config,
        link: Option<&CoreLink>,
        found: &Found,
        progress: &SetupProgress,
        outcome: &mut Outcome,
        close: &mut bool,
    ) {
        let small = theme.typography.description;
        let mut first_focus: Option<cpui::Response> = None;

        segal_cpui::view!(ui, theme, {
            <row class="w-full items-center flex-wrap gap-sm">
                {
                    let summary = tr!(own_text::PROGRESS, done = progress.completed, total = progress.total).to_string();
                    let count = progress.total.saturating_sub(progress.completed);
                    let words = if count == 0 {
                        tr!(own_text::STEPS_DONE, done = progress.completed, total = progress.total).to_string()
                    } else {
                        tr!(own_text::REMAINING_STEPS, done = progress.completed, total = progress.total, count = count).to_string()
                    };
                    if progress.awaiting_readiness {
                        segal_cpui::loading_readout(ui, theme, &own_text::READINESS_WAITING.to_string(), 0);
                    } else {
                        ui.text(words).text_size(small).w_fill().aria_label(summary).text_color(theme.palette.secondary_text);
                    }
                    if !progress.original_captions {
                        let create = ui.button(tr!(astarot_i18n::keys::node_graph::sidebar::EMPTY)).outline().small()
                            .tooltip(astarot_i18n::keys::node_graph::TEMPLATE_HINT.to_string()).response();
                        first_focus = Some(create);
                        if create.clicked() {
                            outcome.create_workflow = true;
                            *close = true;
                        }
                    }
                }
            </row>
        });

        let scale = theme.ui_scaling_percent as f32 / 100.;
        let next = progress.next_step().map(|step| step.id);
        ui.row().w_fill().gap(5. * scale).children(|ui| {
            for step in &progress.steps {
                let color = match step.status {
                    _ if !step.needed => theme.palette.border.alpha(0.35),
                    StepStatus::Ready => theme.palette.success,
                    _ if Some(step.id) == next => theme.palette.primary,
                    _ => theme.palette.secondary_text.alpha(0.28),
                };
                ui.column().w_fill().h(4. * scale).rounded(2. * scale).bg(color).children(|_| {});
            }
        });

        match progress.readiness_status {
            StepStatus::Waiting if progress.awaiting_readiness => {
                self.disclosure = Disclosure::Automatic;
                let last = if progress.step(SetupStepId::Captions).needed { own_text::STEP_CAPTIONS } else { own_text::STEP_START };
                let rows = [
                    (own_text::STEP_MODELS, own_text::CHECK_MODELS),
                    (own_text::STEP_DEVICE, own_text::CHECK_DEVICES),
                    (own_text::STEP_VRCHAT, own_text::CHECK_CHAT),
                    (last, own_text::CHECK_OUTPUT),
                ];
                for (index, (title, hint)) in rows.into_iter().enumerate() {
                    ui.row().w_fill().items_center().gap(theme.spacing.small).p(theme.spacing.small)
                        .rounded(theme.radii.group).bg(theme.palette.surface).children(|ui| {
                            number_disc(ui, theme, 22. * scale, index + 1);
                            let label = format!("{}. {title}", index + 1);
                            if first_focus.is_none() {
                                // Static text cannot take CPUI focus. Give the first heading a
                                // focusable surface when there is no Create workflow button.
                                let font = Font::ui(theme.typography.body).weight(FontWeight::SEMIBOLD);
                                let title = title.to_string();
                                let width = ui.font_system().measure(font, &title).ceil();
                                first_focus = Some(ui.canvas(width, font.size * 1.35).focusable()
                                    .aria_role(Role::Heading).aria_label(label).paint(|p| {
                                        p.text(font, (0., 0.), &title, theme.palette.text);
                                    }));
                            } else {
                                ui.text(title.to_string()).aria_role(Role::Heading).aria_label(label).font_weight(FontWeight::SEMIBOLD);
                            }
                            ui.text(hint.to_string()).w_fill().text_size(small).text_color(theme.palette.secondary_text);
                            status_pill(ui, theme, &step_status_label(StepStatus::Waiting), theme.palette.secondary_text);
                        });
                }
                self.prepare_footer(ui, theme, link, close, first_focus);
                return;
            }
            StepStatus::Failed => {
                segal_cpui::view!(ui, theme, {
                    <status_readout tone={ReadoutTone::Failed} message={&tr!(own_text::READINESS_FAILED).to_string()} />
                });
                let retry = ui.button(tr!(own_text::RETRY)).outline().response();
                first_focus.get_or_insert(retry);
                if retry.clicked() {
                    outcome.retry_readiness = true;
                }
            }
            StepStatus::Ready | StepStatus::NeedsSetup | StepStatus::Waiting => {}
        }

        let microphone = progress.feature(Feature::MicInput).is_some();
        let sends = progress.step(SetupStepId::Vrchat).needed;
        // Step 1: Models (all features evaluated from core's feature_readiness).
        let models = progress.step(SetupStepId::Models);
        let font = Font::ui(theme.typography.body).weight(FontWeight::SEMIBOLD);
        let title_width = [own_text::STEP_MODELS, own_text::STEP_DEVICE, own_text::STEP_VRCHAT, own_text::STEP_CAPTIONS, own_text::STEP_START]
            .into_iter().map(|key| ui.font_system().measure(font, &key.to_string()).ceil() + 2.)
            .fold(92. * scale, f32::max);
        let mut checklist = Checklist { theme, progress, title_width, disclosure: &mut self.disclosure };
        let header = checklist.row(ui, models, own_text::STEP_MODELS, |ui| {
            let mut missing = progress.features.iter().enumerate()
                .filter_map(|(index, item)| (item.status == StepStatus::NeedsSetup).then_some(index));
            let primary = missing.next().filter(|_| missing.next().is_none());
            for (index, item) in progress.features.iter().enumerate() {
                if index > 0 { separator(ui, theme); }
                show_feature_row(ui, theme, item, primary == Some(index), outcome);
                if item.feature == Feature::MicInput
                    && config.transcription().engine.as_deref().is_none_or(|id| id == crate::transcription_page::LOCAL_ENGINE)
                    && config.get("REALTIME_ASR_SETTINGS")["server"] != "external"
                {
                    let settings = config.get("SPEECH_SERVER_SETTINGS");
                    let asr = &settings["profiles"]["asr"];
                    let selected = |key: &str| asr[key].as_str().is_some_and(|path| !path.trim().is_empty());
                    let state = |key| if selected(key) { mic_guide::SELECTED } else { mic_guide::MISSING }.to_string();
                    let mut hint = mic_guide::REUSE.to_string();
                    if !selected("model") || !selected("vad_model") {
                        hint = format!("{}\n{hint}", mic_guide::ACQUIRE);
                    }
                    let words = tr!(mic_guide::MODELS, model = state("model"), vad = state("vad_model")).to_string();
                    crate::resources_page::quiet_line_with_hint(ui, theme, &words, &hint);
                }
            }
            segal_cpui::view!(ui, theme, {
                <row class="w-full items-center gap-xs">
                    {
                        ui.icon(cpui::IconName::Info).text_color(theme.palette.description_text);
                        ui.text(own_text::PREPARE_LEAD).w_fill().text_size(small).text_color(theme.palette.description_text);
                    }
                </row>
            });
        });
        first_focus.get_or_insert(header);

        // Step 2: Device (microphone and virtual microphone).
        let device = progress.step(SetupStepId::Device);
        checklist.row(ui, device, own_text::STEP_DEVICE, |ui| {
            if let StepDetail::Device { mic, mic_required, speaker, virtual_mic, virtual_mic_required } = &device.detail {
                if *mic_required || mic.is_some() {
                    let (tone, words) = match mic {
                        Some(name) => (ReadoutTone::Active, name.clone()),
                        None => (ReadoutTone::Failed, match &found.mic_node {
                            Some((project, _)) => tr!(node_text::MIC_MISSING, name = project.name.as_str()),
                            None => tr!(text::found::MIC_MISSING),
                        }.to_string()),
                    };
                    found_line(ui, theme, tone, &format!("{}: {words}", tr!(text::found::MIC)));
                }
                if microphone {
                    if let Some(level) = found.mic_level {
                        ui.text(tr!(mic_guide::LEVEL, percent = (level * 100.0).round() as u32)).w_fill().text_size(small);
                    } else {
                        ui.text(mic_guide::METER).w_fill().text_size(small);
                    }
                    if sends && let Some(on) = found.mic_chatbox {
                        ui.text(if on { mic_guide::ROUTE_ON } else { mic_guide::ROUTE_OFF }).w_fill().text_size(small);
                    }
                }
                let heard = match speaker {
                    Speaker::Unknown => None,
                    Speaker::Named(name) => Some((ReadoutTone::Active, name.clone())),
                    Speaker::Missing => Some((ReadoutTone::Failed, match &found.speaker_node {
                        Some((project, _)) => tr!(node_text::SPEAKER_MISSING, name = project.name.as_str()),
                        None => tr!(text::found::SPEAKER_MISSING),
                    }.to_string())),
                };
                if let Some((tone, words)) = heard {
                    found_line(ui, theme, tone, &format!("{}: {words}", tr!(text::found::SPEAKER)));
                }
                if *virtual_mic_required
                    && let Some(cable) = virtual_mic
                {
                    let (tone, words) = if *cable {
                        (ReadoutTone::Active, tr!(text::found::VIRTUAL_MIC_FOUND).to_string())
                    } else {
                        (ReadoutTone::Failed, tr!(text::found::VIRTUAL_MIC_MISSING).to_string())
                    };
                    found_line(ui, theme, tone, &format!("{}: {words}", tr!(text::found::VIRTUAL_MIC)));
                }
                let to_choose_again = [
                    found.mic_node.as_ref().filter(|_| *mic_required && mic.is_none()),
                    found.speaker_node.as_ref().filter(|_| *speaker == Speaker::Missing),
                ];
                ui.flow().w_fill().gap(theme.spacing.small).children(|ui| {
                    for (project, node) in to_choose_again.into_iter().flatten() {
                        let open_node = open_node_button(ui, node);
                        if open_node.clicked() {
                            outcome.open_node = Some((project.id, node.id.clone()));
                        }
                    }
                    let open_device = open_page_button(ui, PageId::Device, None);
                    if open_device.clicked() {
                        outcome.open_page = Some(PageId::Device);
                    }
                    if *virtual_mic_required && *virtual_mic == Some(false) {
                        let guide = outline_button_in_room(ui, &tr!(text::found::VIRTUAL_MIC_OPEN).to_string());
                        if guide.clicked() {
                            outcome.open_virtual_mic_guide = true;
                        }
                    }
                });
            }
        });

        // Step 3: VRChat integration (existing 5 s Presence check, never mixed into feature_readiness).
        let vrchat = progress.step(SetupStepId::Vrchat);
        if vrchat.needed {
            checklist.row(ui, vrchat, own_text::STEP_VRCHAT, |ui| {
                if let StepDetail::Vrchat { presence } = vrchat.detail {
                    found_line(ui, theme, presence.tone(), &format!("{}: {}", tr!(text::found::VRCHAT), presence.words()));
                    let open_vrchat = open_page_button(ui, PageId::Vrchat, None);
                    if open_vrchat.clicked() {
                        outcome.open_page = Some(PageId::Vrchat);
                    }
                }
            });
        }

        // Step 4: Captions, and starting via the control panel, which every use needs.
        let captions = progress.step(SetupStepId::Captions);
        let title = if captions.needed { own_text::STEP_CAPTIONS } else { own_text::STEP_START };
        checklist.row(ui, captions, title, |ui| {
            if microphone {
                ui.text(if sends { mic_guide::VERIFY } else { mic_guide::LOCAL }).w_fill().text_size(small);
            }
            if captions.needed {
                let (tone, words) = if captions.status == StepStatus::Ready {
                    (ReadoutTone::Active, tr!(own_text::CAPTIONS_READY).to_string())
                } else {
                    (ReadoutTone::Warning, tr!(own_text::CAPTIONS_OFF).to_string())
                };
                found_line(ui, theme, tone, &words);
            }
            ui.flow().w_fill().gap(theme.spacing.small).children(|ui| {
                if captions.needed {
                    let open_captions = open_page_button(ui, PageId::Vr, None);
                    if open_captions.clicked() {
                        outcome.open_page = Some(PageId::Vr);
                    }
                }
                let open_panel = ui.button(tr!(own_text::OPEN_CONTROL_PANEL)).outline().response();
                if open_panel.clicked() {
                    outcome.open_control_panel = true;
                }
            });
        });

        self.prepare_footer(ui, theme, link, close, first_focus);
    }

    fn prepare_footer(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, link: Option<&CoreLink>, close: &mut bool, first_focus: Option<cpui::Response>) {
        segal_cpui::view!(ui, theme, {
            <separator />
            <row class="w-full flex-wrap items-center gap-sm">
                {
                    let back = ui.button(tr!(own_text::BACK)).icon(cpui::IconName::ArrowLeft).ghost().small().response();
                    if back.clicked() {
                        self.step = Step::Uses;
                        self.back_to_uses = true;
                        self.disclosure = Disclosure::Automatic;
                    }
                    ui.column().w_fill().children(|_| {});
                    let later = ui.button(tr!(text::LATER)).small().ghost().response();
                    if later.clicked() {
                        *close = true;
                    }
                    let done = ui.button(tr!(text::DONE)).small().outline().tooltip(own_text::DONE_HINT.to_string()).response();
                    if done.clicked() {
                        // Ends the suggestion; nothing is turned on.
                        if let Some(link) = link.filter(|link| link.is_ready()) {
                            self.end.send_command(
                                link,
                                CoreCommand::SetSwitch { switch: CoreSwitch::FirstRunSetup, enabled: false },
                            );
                        }
                        *close = true;
                    }
                }
            </row>
        });
        // Focus the first control near the top of the step rather than Done at the foot, so
        // CPUI does not scroll the top of the checklist out of view when the step opens.
        if let Some(first) = first_focus {
            focus_when_shown(ui, &first);
        }
    }
}

pub(crate) fn step_status_label(status: StepStatus) -> String {
    match status {
        StepStatus::Ready => tr!(own_text::STATE_READY).to_string(),
        StepStatus::NeedsSetup => tr!(own_text::STATE_NEEDS_SETUP).to_string(),
        StepStatus::Waiting => tr!(own_text::STATE_WAITING).to_string(),
        StepStatus::Failed => tr!(own_text::STATE_FAILED).to_string(),
    }
}

fn step_status_color(theme: &SegalTheme, status: StepStatus) -> cpui::Color {
    match status {
        StepStatus::Ready => theme.palette.state_active,
        StepStatus::NeedsSetup => theme.palette.state_warning,
        StepStatus::Waiting => theme.palette.secondary_text,
        StepStatus::Failed => theme.palette.state_failed,
    }
}

#[derive(Default)]
enum Disclosure {
    #[default]
    Automatic,
    Selected(Option<SetupStepId>),
}

struct Checklist<'a> {
    theme: &'a SegalTheme,
    progress: &'a SetupProgress,
    title_width: f32,
    disclosure: &'a mut Disclosure,
}

fn collapsed_summary(step: &SetupStep) -> String {
    match &step.detail {
        StepDetail::Models { .. } => String::new(), // The count stays in the status pill.
        StepDetail::Device { mic, mic_required, speaker, virtual_mic, virtual_mic_required } => {
            let mut names = Vec::new();
            if *mic_required && mic.is_none() {
                names.push(own_text::MIC_ABSENT.to_string());
            } else if let Some(name) = mic {
                names.push(name.clone());
            }
            match speaker {
                Speaker::Named(name) => names.push(name.clone()),
                Speaker::Missing => names.push(own_text::SPEAKER_ABSENT.to_string()),
                Speaker::Unknown => {}
            }
            if *virtual_mic_required && *virtual_mic == Some(false) {
                names.push(own_text::VIRTUAL_MIC_ABSENT.to_string());
            }
            names.join(" · ")
        }
        StepDetail::Vrchat { presence: crate::vrchat_page::Presence::SendingOff } => own_text::SENDING_OFF_SHORT.to_string(),
        StepDetail::Vrchat { presence } => presence.words().to_string(),
        StepDetail::Captions { .. } if !step.needed => own_text::OPEN_CONTROL_PANEL.to_string(),
        StepDetail::Captions { .. } if step.status != StepStatus::Ready => own_text::CAPTION_OFF_SHORT.to_string(),
        StepDetail::Captions { desktop, vr_small, vr_large, .. } => {
            let mut names = Vec::new();
            if *desktop == Some(true) { names.push(text::uses::display_default::DESKTOP_CAPTIONS.to_string()); }
            if *vr_small { names.push(text::uses::display_default::VR_CAPTIONS.to_string()); }
            if *vr_large { names.push(own_text::MULTI_CAPTIONS.to_string()); }
            names.join(" · ")
        }
    }
}

impl Checklist<'_> {
    fn row(&mut self, ui: &mut Ui<'_>, step: &SetupStep, title: astarot_i18n::Key, body: impl FnOnce(&mut Ui<'_>)) -> cpui::Response {
        let theme = self.theme;
        let p = theme.palette;
        let next = self.progress.next_step().map(|step| step.id);
        let open = match self.disclosure {
            Disclosure::Automatic => next == Some(step.id),
            Disclosure::Selected(selected) => *selected == Some(step.id),
        };
        let current = next == Some(step.id);
        let ready = step.needed && step.status == StepStatus::Ready;
        let number = self.progress.number_of(step.id);
        let title = title.to_string();
        let scale = theme.ui_scaling_percent as f32 / 100.;
        let state = match step.status {
            _ if !step.needed => String::new(),
            StepStatus::Ready => own_text::STEP_COMPLETE.to_string(),
            StepStatus::NeedsSetup if current => own_text::STEP_CURRENT.to_string(),
            StepStatus::NeedsSetup => own_text::STEP_NEEDED.to_string(),
            status => step_status_label(status),
        };
        let color = if ready { p.success } else if current && step.status == StepStatus::NeedsSetup { p.primary } else { step_status_color(theme, step.status) };
        let state = if let StepDetail::Models { ready, total } = &step.detail {
            format!("{state} · {ready}/{total}")
        } else {
            state
        };
        let narrow = ui.available_width() < 406. * scale;
        let background = if open { segal_cpui::tint_over(p.primary.alpha(0.12), p.surface) } else { p.surface };
        let style = Style::column().w_fill().px(if narrow { theme.spacing.small } else { 14. * scale })
            .bg(background).rounded(theme.radii.group).border(1., if open { p.primary.alpha(0.6) } else { p.border });
        let ((button, pressed), row) = block(ui, style, Role::Group, &title, |ui| {
            let hint = if open { own_text::STEP_COLLAPSE } else { own_text::STEP_EXPAND }.to_string();
            let icon = if open { cpui::IconName::ChevronUp } else { cpui::IconName::ChevronDown };
            let summary = if open { String::new() } else { collapsed_summary(step) };
            let (button, header) = ui.row().w_fill().items_center().gap(theme.spacing.small).py(9. * scale).children_with_response(|ui| {
                let side = 24. * scale;
                ui.canvas(side, side).pointer_events_none().paint(|draw| {
                    let font = Font::ui(theme.typography.description).weight(FontWeight::SEMIBOLD);
                    let label = number.to_string();
                    draw.rounded(Rect::new(0., 0., side, side), side * 0.5, color);
                    if !current {
                        let fill = segal_cpui::tint_over(color.alpha(0.14), background);
                        draw.rounded(Rect::new(scale, scale, side-2.*scale, side-2.*scale), side * 0.5, fill);
                    }
                    if ready {
                        draw.line((side*0.26,side*0.5),(side*0.44,side*0.68),1.5*scale,color);
                        draw.line((side*0.44,side*0.68),(side*0.75,side*0.32),1.5*scale,color);
                    } else {
                        let x = (side-draw.measure(font,&label))*0.5;
                        draw.text(font,(x,(side-font.size*1.35)*0.5),&label,if current { p.on_primary } else { color });
                    }
                });
                let labels = if narrow { ui.column() } else { ui.row().items_center().gap(theme.spacing.small) };
                labels.w_fill().children(|ui| {
                    let heading = ui.text(&title).aria_role(Role::Heading).aria_label(format!("{number}. {title}")).font_weight(FontWeight::SEMIBOLD);
                    if narrow { heading.w_fill(); } else { heading.w(self.title_width); }
                    if !summary.is_empty() {
                        ui.text(&summary).w_fill().truncate().tooltip(&summary).text_color(p.secondary_text).text_size(theme.typography.description);
                    }
                    if narrow && step.needed { status_pill(ui, theme, &state, color); }
                });
                if !narrow && step.needed { status_pill(ui, theme, &state, color); }
                ui.button("").small().icon(icon).ghost().aria_label(&title).tooltip(&hint).aria_description(&hint).response()
            });
            if open {
                separator(ui, theme);
                ui.column().w_fill().py(theme.spacing.medium).gap(theme.spacing.small).children(body);
            }
            (button, header.clicked() || button.clicked())
        });
        // A closed card is one target. Once open, its controls must never trigger a fold.
        if pressed || (!open && row.clicked()) {
            *self.disclosure = Disclosure::Selected((!open).then_some(step.id));
            ui.focus(&button);
            ui.request_repaint();
        }
        button
    }
}

/// One question or step of the setup: what stands in a box of its own.
struct Section<'a> {
    /// Its place among the questions.
    number: usize,
    title: &'a str,
    /// What a step still needs. A question has none.
    status: Option<StepStatus>,
    role: Role,
    /// Its few short controls stand at the end of its heading, where there is room for both.
    beside: bool,
}

/// Declares `body` in the box of `section`, under its number and name.
fn section(ui: &mut Ui<'_>, theme: &SegalTheme, section: Section<'_>, body: impl FnOnce(&mut Ui<'_>)) {
    let Section { number, title, status, role, beside } = section;
    // The dialog keeps its width where the words are large.
    let narrow = ui.available_width() < 3.2 * theme.ui_scaling_percent as f32;
    let (side, end) = if narrow {
        (1.5 * theme.spacing.xsmall, 1.5 * theme.spacing.xsmall)
    } else {
        (theme.spacing.medium, 1.25 * theme.spacing.small)
    };
    let style = Style::column()
        .w_fill()
        .px(side)
        .py(end)
        .gap(theme.spacing.small)
        .bg(theme.palette.surface)
        .border(1.0, theme.palette.border)
        .rounded(theme.radii.group);
    let style = if status.is_none() { segal_cpui::style!(theme, "w-full gap-xs") } else { style };
    block(ui, style, role, title, |ui| {
        // The body has one parent in both places: a control's id comes from its parent, and its
        // focus from its id.
        let place = if beside && !narrow { ui.row().items_start() } else { ui.column() };
        place.w_fill().gap(theme.spacing.small).children(|ui| {
            segal_cpui::view!(ui, theme, {
                <row class="w-full gap-sm items-start">
                    {
                        // One height for the disc and the lines of the words, so that the number and the
                        // state stand at the first line of a name that wraps.
                        let line = (theme.typography.readout * 1.7).round();
                        if status.is_some() { number_disc(ui, theme, line, number); }
                        let heading = if status.is_none() && beside { text::uses::LEAD.to_string() } else { title.to_owned() };
                        ui.text(heading)
                            .aria_role(Role::Heading)
                            .aria_label(format!("{number}. {title}"))
                            .w_fill()
                            .line_height(line)
                            .text_size(theme.typography.subheading)
                            .font_weight(FontWeight::SEMIBOLD);
                        if let Some(status) = status {
                            step_status(ui, theme, line, status);
                        }
                    }
                </row>
            });
            body(ui);
        });
    });
}

/// The number at the head of a section. Its heading's name says it to assistive technology.
fn number_disc(ui: &mut Ui<'_>, theme: &SegalTheme, side: f32, number: usize) {
    let font = Font::ui(theme.typography.readout).weight(FontWeight::SEMIBOLD);
    let (ground, ink) = (theme.palette.selected, theme.palette.text);
    ui.canvas(side, side).paint(|p| {
        p.rounded(Rect::new(0.0, 0.0, side, side), side / 2.0, ground);
        let words = number.to_string();
        let width = p.measure(font, &words);
        p.text(font, ((side - width) / 2.0, (side - theme.typography.readout * 1.35) / 2.0), &words, ink);
    });
}

/// The state of a step or a feature, at the right edge of its heading: the states of the steps
/// stand under each other there. `line` is the height of the heading's lines.
fn step_status(ui: &mut Ui<'_>, theme: &SegalTheme, line: f32, status: StepStatus) {
    ui.text(step_status_label(status))
        .line_height(line)
        .text_size(theme.typography.description)
        .text_color(step_status_color(theme, status));
}

/// What was found: a plain line where nothing is left to do, and a readout where something is.
fn found_line(ui: &mut Ui<'_>, theme: &SegalTheme, tone: ReadoutTone, words: &str) {
    if tone == ReadoutTone::Active {
        ui.text(words).aria_role(Role::Status).aria_label(words).w_fill().text_color(theme.palette.secondary_text);
    } else {
        segal_cpui::view!(ui, theme, {
            <status_readout tone={tone} message={words} />
        });
    }
}

fn status_pill(ui: &mut Ui<'_>, theme: &SegalTheme, state: &str, color: cpui::Color) {
    ui.row().px(theme.spacing.small).py(2).rounded(theme.typography.body)
        .bg(color.alpha(0.14)).border(1., color.alpha(0.45)).children(|ui| {
            ui.text(state).text_size(theme.typography.description).text_color(color);
        });
}

fn feature_action_label(feature: Feature) -> Option<String> {
    match feature {
        Feature::Rvc => Some(tr!(text::rvc::ACTION).to_string()),
        _ => None,
    }
}

pub(crate) fn feature_status_words(item: &FeatureProgress) -> Option<String> {
    match item.status {
        StepStatus::Ready => Some(safeguard::NO_BLOCK.to_string()),
        StepStatus::Waiting => item.block.as_ref().map(short_block_reason),
        StepStatus::Failed => None,
        StepStatus::NeedsSetup => item.block.as_ref().map(short_block_reason),
    }
}

/// Concise one-line explanation of a core `feature_readiness` block for the setup checklist.
/// Falls back to [`crate::feature_switches::Block::words`] for any other reason code.
fn short_block_reason(block: &crate::feature_switches::Block) -> String {
    match block.reason.as_str() {
        "asr_engine" => tr!(own_text::REASON_ASR_ENGINE).to_string(),
        "asr_models" => tr!(own_text::REASON_ASR_MODELS).to_string(),
        crate::setup_progress::ASR_DOWNLOADING => tr!(own_text::REASON_ASR_DOWNLOADING).to_string(),
        "translation_model" => tr!(own_text::REASON_TRANSLATION_MODEL).to_string(),
        "translation_unavailable" => tr!(own_text::REASON_TRANSLATION_UNAVAILABLE).to_string(),
        "translation_downloading" => tr!(own_text::REASON_TRANSLATION_DOWNLOADING).to_string(),
        "ocr_models" => tr!(own_text::REASON_OCR_MODELS).to_string(),
        "ocr_language" => tr!(own_text::REASON_OCR_LANGUAGE).to_string(),
        "tts_source" | "tts_output_device" | "tts_model" => tr!(own_text::REASON_TTS).to_string(),
        "rvc_model" | "rvc_output_device" | "rvc_route" => tr!(own_text::REASON_RVC).to_string(),
        _ => block.words(),
    }
}

fn show_feature_row(ui: &mut Ui<'_>, theme: &SegalTheme, item: &FeatureProgress, primary: bool, outcome: &mut Outcome) {
    let name = item.feature.page().label().to_string();
    let label = if item.feature == Feature::ChatReading {
        text::ocr::ACTION.to_string()
    } else {
        page_button_label(item.target, feature_action_label(item.feature))
    };
    let ready = item.status == StepStatus::Ready;
    let narrow = ui.available_width() < 3.5 * theme.ui_scaling_percent as f32;
    let row = if narrow { ui.column() } else { ui.row().items_center() };
    row.w_fill().gap(theme.spacing.small).children(|ui| {
        if ready {
            segal_cpui::view!(ui, theme, {
                <row class="w-full items-center flex-wrap gap-sm">
                    {
                        ui.icon(cpui::IconName::Check).text_color(theme.palette.success);
                        ui.text(name).font_weight(FontWeight::MEDIUM);
                        segal_cpui::view!(ui, theme, {
                            <text class="text-description text-secondary">{own_text::STATE_READY}</text>
                        });
                    }
                </row>
            });
        } else {
            segal_cpui::view!(ui, theme, {
                <col class="w-full gap-xs">
                    {
                        segal_cpui::view!(ui, theme, {
                            <text class="w-full font-semibold">{name}</text>
                        });
                        let reason = feature_status_words(item).unwrap_or_else(|| step_status_label(item.status));
                        segal_cpui::view!(ui, theme, {
                            <text class="w-full text-description text-secondary">{reason}</text>
                        });
                    }
                </col>
            });
        }
        let button = if ready {
            ui.button(own_text::STEP_CHANGE)
        } else {
            ui.button(own_text::STEP_SETTINGS).icon_end(cpui::IconName::ArrowRight)
        };
        let button = if primary { button.primary() } else { button.outline() };
        if button.small().aria_label(&label).tooltip(&label).clicked() {
            outcome.open_page = Some(item.target);
        }
    });
}

fn open_page_button(ui: &mut Ui<'_>, page: PageId, action: Option<String>) -> cpui::Response {
    outline_button_in_room(ui, &page_button_label(page, action))
}

fn page_button_label(page: PageId, action: Option<String>) -> String {
    let name = page.label().to_string();
    match action {
        Some(action) => tr!(page_link::DO, action = action, page = name).to_string(),
        None => tr!(page_link::OPEN, page = name).to_string(),
    }
}

/// A checkbox whose label wraps inside its container instead of overflowing the dialog's edge.
/// Clicking anywhere on the label toggles the checkbox and moves keyboard focus to it.
pub(crate) fn wrapped_checkbox(ui: &mut Ui<'_>, theme: &SegalTheme, checked: &mut bool, words: &str, disabled: bool) -> cpui::Response {
    let (mut response, target) = ui
        .row()
        .w_fill()
        .gap(theme.spacing.small)
        .items_start()
        .disabled(disabled)
        .children_with_response(|ui| {
            let response = ui.checkbox(checked, "").aria_label(words).disabled(disabled).response();
            let color = if disabled { theme.palette.description_text } else { theme.palette.text };
            ui.text(words).w_fill().text_color(color);
            response
        });
    let let_go = target.released() || response.released();
    let across = let_go && !response.clicked() && (target.hovered() || response.hovered());
    if (target.clicked() || across) && !disabled {
        *checked = !*checked;
        response.mark_changed();
        ui.focus(&response);
        ui.request_repaint();
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup_progress::{ReadinessSource, SetupInputs, evaluate};

    #[test]
    fn a_long_consent_reserves_multiple_lines_without_ticking_the_box() {
        struct Review(SegalTheme, bool, f32);
        impl cpui::App for Review {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let (_, row) = ui.column().w(300.).children_with_response(|ui| {
                    wrapped_checkbox(ui, &self.0, &mut self.1, "I have checked the download size and accept the license terms for this model.", false);
                });
                self.2 = row.rect().h;
            }
        }
        let mut app = Review(SegalTheme::lilac().with_ui_scaling(200), false, 0.);
        let mut ctx = cpui::Context::new(app.0.to_cpui_theme());
        let mut target = cpui::Offscreen::new(320., 500., 1.).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        assert!(app.2 > 2. * app.0.typography.body, "consent height={}", app.2);
        assert!(!app.1);
    }

    #[test]
    fn feature_status_words_reflect_core_readiness_states() {
        let _language = astarot_i18n::testing::use_language("en");
        let waiting = evaluate(&SetupInputs::default());
        assert_eq!(feature_status_words(waiting.feature(Feature::Tts).unwrap()), None);

        let failed = evaluate(&SetupInputs { readiness: ReadinessSource::Failed, ..SetupInputs::default() });
        assert_eq!(feature_status_words(failed.feature(Feature::Tts).unwrap()), None);

        let loaded = evaluate(&SetupInputs {
            readiness: ReadinessSource::Loaded(json!({
                "tts": { "ready": true },
                "translation": { "ready": false, "reason": "translation_model", "action": "translation" },
                "transcription_send": { "ready": false, "reason": "asr_engine", "action": "transcription" },
            })),
            ..SetupInputs::default()
        });
        assert_eq!(feature_status_words(loaded.feature(Feature::Tts).unwrap()), Some(safeguard::NO_BLOCK.to_string()));
        assert_eq!(
            feature_status_words(loaded.feature(Feature::Translation).unwrap()),
            Some(own_text::REASON_TRANSLATION_MODEL.to_string())
        );
        assert_eq!(
            feature_status_words(loaded.feature(Feature::MicInput).unwrap()),
            Some(own_text::REASON_ASR_ENGINE.to_string())
        );
    }

    #[test]
    fn the_uses_say_what_the_second_step_looks_at() {
        let everything = focus_of(None);
        assert!(everything.mic_input && everything.listening && everything.translation && everything.speech && everything.rvc && everything.ocr && everything.virtual_mic);
        assert_eq!(focus_of(Some(&[Purpose::All])), everything);

        let translation = focus_of(Some(&[Purpose::Translation]));
        assert!(translation.mic_input && translation.listening && translation.translation);
        assert!(!translation.speech && !translation.rvc && !translation.ocr && !translation.virtual_mic);

        let nonverbal = focus_of(Some(&[Purpose::Nonverbal]));
        assert!(nonverbal.listening && nonverbal.speech && nonverbal.ocr && nonverbal.virtual_mic);
        assert!(!nonverbal.mic_input && !nonverbal.translation && !nonverbal.rvc);

        let voice = focus_of(Some(&[Purpose::VoiceChanger]));
        assert!(voice.rvc && voice.virtual_mic);
        assert!(!voice.recognition() && !voice.translation && !voice.speech && !voice.ocr);

        let accessibility = focus_of(Some(&[Purpose::Accessibility]));
        assert!(accessibility.listening && accessibility.ocr);
        assert!(!accessibility.mic_input && !accessibility.translation && !accessibility.speech && !accessibility.rvc && !accessibility.virtual_mic);
    }
}
