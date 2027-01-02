//! The control panel, drawn off screen from made-up states: what the mute and the icons of the
//! inputs and the outputs show, what a press of each asks its host for, the keyboard, both languages
//! and narrow windows.
//!
//! The panel only draws and says what was pressed. The presses reaching a running core are
//! covered in `native/app/tests/control_panel.rs`.

use std::time::{Duration, Instant};

use astarot_i18n::keys::main_page as main_page_text;
use astarot_i18n::keys::{companion, node_graph as ng, voice, voice_ui};
use astarot_core::controller::messages::plan::free_graph::WorkflowTemplate;
use astarot_ui::voice_controls::{VoiceAction, VoiceState};
use astarot_ui::feature_switches::Block;
use astarot_ui::settings_frame::PageId;
use astarot_ui::message_box::SendRules;
use astarot_ui::io_switch::ChatBlock;
use astarot_ui::panel::{ChatView, MessageView, PanelRefusal, PhraseButton, WorkflowsView};
use astarot_ui::io_flow::Projects;
use astarot_ui::node_graph::LiveAudienceSummary;
use astarot_ui::{ControlPanel, Feature, PanelAction, PanelContext, SwitchView};
use cpui::accesskit::{Node, NodeId, Role, Toggled};
use cpui::{App, Context, Key, Offscreen, Rect, Ui};
use segal_cpui::SegalTheme;
use serde_json::json;

struct Host {
    panel: ControlPanel,
    theme: SegalTheme,
    ready: bool,
    ended: bool,
    startup_step: Option<u8>,
    voice: VoiceState,
    talk: Option<astarot_ui::core_link::talk_ai::Snapshot>,
    switches: Vec<SwitchView>,
    explained: Option<Feature>,
    switch_refusal: Option<PanelRefusal>,
    message: Option<MessageView<'static>>,
    captions: Option<bool>,
    chat: Option<ChatView<'static>>,
    workflows: Option<WorkflowsView>,
    phrases: Vec<PhraseButton>,
    plugin_actions: Vec<astarot_ui::panel::PluginActionInfo>,
    armed_confirm: Option<astarot_ui::panel::ArmedConfirm>,
    escape_consumed: bool,
    draft: String,
    /// Everything the panel asked for, in order.
    asked: Vec<PanelAction>,
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let theme = self.theme;
        let actions = self.panel.show(
            ui,
            &PanelContext {
                theme: &theme,
                ready: self.ready,
                ended: self.ended,
                startup_step: self.startup_step,
                voice: &self.voice,
                talk: self.talk.clone(),
                switches: &self.switches,
                explained: self.explained,
                switch_refusal: self.switch_refusal.as_ref(),
                message: self.message,
                chat: self.chat,
                caption_overlay: self.captions,
                workflows: self.workflows.as_ref(),
                phrases: &self.phrases,
                plugin_actions: &self.plugin_actions,
                armed_confirm: self.armed_confirm.clone(),
                escape_consumed: self.escape_consumed,
            },
            &mut self.draft,
        );
        self.asked.extend(actions);
    }
}

struct Stage {
    ctx: Context,
    target: Offscreen,
    app: Host,
    start: Instant,
    ms: u64,
}

impl Stage {
    fn new(voice: VoiceState) -> Self {
        Self::sized(voice, 340.0, 420.0, 100)
    }

    fn sized(voice: VoiceState, width: f32, height: f32, scaling: i64) -> Self {
        let theme = SegalTheme::lilac().with_reduced_motion(true).with_ui_scaling(scaling);
        let app = Host {
            panel: ControlPanel::new(),
            theme,
            ready: true,
            ended: false,
            startup_step: None,
            voice,
            talk: None,
            switches: Vec::new(),
            explained: None,
            switch_refusal: None,
            message: None,
            captions: None,
            chat: None,
            workflows: None,
            phrases: Vec::new(),
            plugin_actions: Vec::new(),
            armed_confirm: None,
            escape_consumed: false,
            draft: String::new(),
            asked: Vec::new(),
        };
        let mut ctx = Context::new(theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let target = Offscreen::new(width, height, 1.0).expect("offscreen");
        let mut stage = Self { ctx, target, app, start: Instant::now(), ms: 0 };
        stage.frames(3);
        stage
    }

    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.ms += 16;
            self.ctx.input.time = Some(self.start + Duration::from_millis(self.ms));
            let _ = self.ctx.frame(&mut self.target, &mut self.app);
        }
    }

    fn key(&mut self, key: Key) {
        self.ctx.input.keys.push(key);
        self.frames(3);
    }

    /// Tab and back: the keyboard leaves the widget it is on and comes back to it.
    fn tab_away_and_back(&mut self) {
        self.key(Key::Tab);
        self.ctx.input.shift = true;
        self.ctx.input.keys.push(Key::Tab);
        self.frames(1);
        self.ctx.input.shift = false;
        self.frames(2);
    }

    fn click(&mut self, role: Role, label: &str) {
        let r = self.rect(role, label);
        self.press_at(r.x + r.w / 2.0, r.y + r.h / 2.0);
    }

    /// A press and release of the pointer at `x`, `y`.
    fn press_at(&mut self, x: f32, y: f32) {
        self.ctx.input.pointer = Some((x, y));
        self.frames(1);
        (self.ctx.input.pressed, self.ctx.input.down) = (true, true);
        self.frames(1);
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
        self.frames(1);
        self.ctx.input.pointer = None;
        self.frames(3);
    }

    fn nodes(&self) -> Vec<(NodeId, Node)> {
        self.ctx.accessibility().nodes
    }

    fn find(&self, role: Role, label: &str) -> Option<Node> {
        self.nodes().into_iter().find(|(_, n)| n.role() == role && n.label() == Some(label)).map(|(_, n)| n)
    }

    fn node(&self, role: Role, label: &str) -> Node {
        self.find(role, label).unwrap_or_else(|| panic!("no {role:?} named {label}: {:?}", self.names()))
    }

    fn rect(&self, role: Role, label: &str) -> Rect {
        let b = self.node(role, label).bounds().expect("bounds");
        Rect::new(b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32)
    }

    fn names(&self) -> Vec<(Role, String)> {
        self.nodes().into_iter().filter_map(|(_, n)| Some((n.role(), n.label()?.to_owned()))).collect()
    }

    fn says(&self, words: &str) -> bool {
        self.nodes().iter().any(|(_, n)| [n.label(), n.value(), n.description()].into_iter().flatten().any(|text| text.contains(words)))
    }

    /// The words of the tooltip that is open, if one is: CPUI's tooltip holds them as its text.
    fn tooltip(&self) -> Option<String> {
        let nodes = self.nodes();
        let (_, tip) = nodes.iter().find(|(_, n)| n.role() == Role::Tooltip)?;
        let words = |n: &Node| n.value().or(n.label()).map(str::to_owned);
        words(tip).or_else(|| nodes.iter().filter(|(id, _)| tip.children().contains(id)).find_map(|(_, n)| words(n)))
    }

    fn focused(&self) -> Option<(Role, String)> {
        let tree = self.ctx.accessibility();
        let focus = tree.focus;
        let node = tree.nodes.into_iter().find(|(id, n)| *id == focus && n.role() != Role::Window)?.1;
        Some((node.role(), node.label().unwrap_or_default().to_owned()))
    }

    fn tab_to(&mut self, role: Role, label: &str) {
        for _ in 0..20 {
            if self.focused() == Some((role, label.to_owned())) {
                return;
            }
            self.key(Key::Tab);
        }
        panic!("Tab never reached {role:?} {label}: {:?}", self.focused());
    }

    fn take_asked(&mut self) -> Vec<PanelAction> {
        std::mem::take(&mut self.app.asked)
    }

    /// The pixels of the last frame inside `r`, as `[red, green, blue]`.
    fn pixels_in(&self, r: Rect) -> Vec<[u8; 3]> {
        let snap = self.target.snapshot();
        let (x0, y0) = (r.x.ceil() as usize, r.y.ceil() as usize);
        let (x1, y1) = ((r.x + r.w).floor() as usize, (r.y + r.h).floor() as usize);
        (y0..y1.min(snap.height as usize))
            .flat_map(|y| (x0..x1.min(snap.width as usize)).map(move |x| (x, y)))
            .map(|(x, y)| {
                let argb = snap.pixels[y * snap.width as usize + x];
                [(argb >> 16) as u8, (argb >> 8) as u8, argb as u8]
            })
            .collect()
    }
}

fn speaking(queued: u64) -> VoiceState {
    let mut voice = VoiceState::default();
    voice.apply_status(&json!({ "active": true, "queued": queued }));
    voice
}

fn muted(phase: &str) -> VoiceState {
    let mut voice = VoiceState::default();
    voice.apply_route(&json!({ "observation_id": "1", "requested_muted": true, "phase": phase }));
    voice
}

fn mute_name() -> String {
    voice_ui::MUTE_ROW.to_string()
}

#[test]
fn the_top_has_the_mute_as_an_icon_and_no_button_that_stops_speech_alone() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = Stage::new(speaking(3));
        stage.app.workflows = Some(workflows());
        stage.frames(3);
        // Speech that plays makes nothing come or go: "Stop all" ends it, as everything else.
        let stop = astarot_i18n::keys::io_flow::STOP_ALL.to_string();
        assert!(!stage.node(Role::Button, &stop).is_disabled(), "{language}");
        assert!(!stage.names().iter().any(|(_, name)| name.starts_with(&voice_ui::TOPBAR_STOP.to_string())), "{language}: {:?}", stage.names());
        let (mute, stop) = (stage.rect(Role::Button, &mute_name()), stage.rect(Role::Button, &stop));
        assert!(mute.w == mute.h && mute.x + mute.w <= stop.x, "{language}: {mute:?} {stop:?}");
        for key in [companion::OPEN_SETTINGS, companion::CLOSE, companion::QUIT] {
            assert!(stage.find(Role::Button, &key.to_string()).is_some(), "{language}: {key:?}");
        }
    }
}

#[test]
fn the_top_fits_narrow_and_scaled_panels_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        for (width, height, scaling) in [(280.0, 240.0, 100), (340.0, 420.0, 100), (340.0, 420.0, 150), (280.0, 300.0, 200)] {
            let mut stage = Stage::sized(muted("muted"), width, height, scaling);
            stage.app.workflows = Some(workflows());
            stage.frames(3);
            let (mute, stop) = (stage.rect(Role::Button, &mute_name()), stage.rect(Role::Button, &astarot_i18n::keys::io_flow::STOP_ALL.to_string()));
            let at = format!("{language} {width}x{height} at {scaling}%: mute {mute:?}, stop {stop:?}");
            for rect in [mute, stop] {
                assert!(rect.w > 0.0 && rect.x >= 0.0 && rect.x + rect.w <= width + 0.5, "{at}");
                assert!(rect.y >= 0.0 && rect.y + rect.h <= height + 0.5, "{at}");
            }
            assert!(mute.x + mute.w <= stop.x + 0.5 || mute.y + mute.h <= stop.y + 0.5, "the two do not overlap; {at}");
        }
    }
}

#[test]
fn mute_shows_the_reported_mute_and_asks_for_the_toggle() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(VoiceState::default());
    let mute = stage.node(Role::Button, &mute_name());
    assert_eq!(mute.toggled(), Some(Toggled::False));
    stage.click(Role::Button, &mute_name());
    assert_eq!(stage.take_asked(), [PanelAction::ToggleMute]);
    // The press changes nothing by itself: the panel shows the core's mute, which has not come.
    assert_eq!(stage.node(Role::Button, &mute_name()).toggled(), Some(Toggled::False));

    stage.app.voice = muted("muted");
    stage.frames(3);
    assert_eq!(stage.node(Role::Button, &mute_name()).toggled(), Some(Toggled::True));
    // The press left the focus on it, where no tooltip opens: the keyboard comes to it.
    stage.tab_away_and_back();
    stage.tab_to(Role::Button, &mute_name());
    // With the keyboard on it, its tooltip says what it silences and that recognition goes on.
    let tip = stage.tooltip().expect("a tooltip");
    assert!(tip.contains(&voice::MUTE_SCOPE_EXTERNAL.to_string()), "{tip}");
    stage.key(Key::Space);
    assert_eq!(stage.take_asked(), [PanelAction::ToggleMute], "pressed again it asks to unmute");
}

#[test]
fn unmuting_cannot_be_pressed_until_the_route_has_confirmed_the_mute() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::new(muted("confirming"));
    assert!(stage.node(Role::Button, &mute_name()).is_disabled());
    stage.click(Role::Button, &mute_name());
    assert_eq!(stage.take_asked(), []);
}

#[test]
fn recovery_commands_are_available_only_after_the_engine_ends() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = with_switches(six());
    stage.app.ready = false;
    stage.frames(3);
    assert!(stage.says(&companion::STATE_STARTING.to_string()));
    assert!(stage.find(Role::Button, "Restart ASTAROT").is_none());
    stage.click(Role::Button, &name(Feature::MicInput));
    assert_eq!(stage.take_asked(), [], "nothing is sent to a core that is not ready");

    // A core that ended is not said to be starting.
    stage.app.ended = true;
    stage.frames(3);
    assert!(stage.says("Engine disconnected") && !stage.says(&companion::STATE_STARTING.to_string()));
    assert!(stage.node(Role::Button, &mute_name()).is_disabled());
    assert!(stage.find(Role::Button, &name(Feature::MicInput)).is_none());
    assert!(stage.take_asked().is_empty());
    stage.click(Role::Button, "Open startup log folder");
    stage.click(Role::Button, "Restart ASTAROT");
    assert_eq!(stage.take_asked(), [PanelAction::OpenStartupLogs, PanelAction::Restart]);

    stage.click(Role::Button, &companion::OPEN_SETTINGS.to_string());
    stage.click(Role::Button, &companion::QUIT.to_string());
    stage.click(Role::Button, &companion::CLOSE.to_string());
    assert_eq!(stage.take_asked(), [PanelAction::OpenSettings, PanelAction::Quit, PanelAction::Close]);
}

#[test]
fn escape_closes_the_panel() {
    let mut stage = Stage::new(VoiceState::default());
    stage.key(Key::Escape);
    assert_eq!(stage.take_asked(), [PanelAction::Close]);
}

#[test]
fn a_refusal_is_said_on_the_panel() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut voice = speaking(0);
    voice.press_stop(Instant::now());
    voice.stop_refused(Some("voice_request_unconfirmed"));
    let refusal = voice.refusal().expect("refused").clone();
    assert_eq!(refusal.action, VoiceAction::Stop);
    let stage = Stage::new(voice);
    assert!(stage.says(&refusal.words()), "{:?}", stage.names());
}

// ---- The icons of the inputs and the outputs ----

fn switch(feature: Feature) -> SwitchView {
    SwitchView { feature, on: false, pending: false, starting: false, waiting: false, block: None, status: None, level: None }
}

/// The features in the order the panel shows them: the way of a message.
const SHOWN: [Feature; 6] = [Feature::MicInput, Feature::Listening, Feature::ChatReading, Feature::Translation, Feature::Tts, Feature::Rvc];

fn six() -> Vec<SwitchView> {
    Feature::ALL.iter().map(|feature| switch(*feature)).collect()
}

fn with_switches(switches: Vec<SwitchView>) -> Stage {
    let mut stage = Stage::new(VoiceState::default());
    stage.app.switches = switches;
    stage.frames(3);
    stage
}

fn name(feature: Feature) -> String {
    feature.label().to_string()
}

fn chat_name() -> String {
    ng::stage2::KIND_VRCHAT_CHAT.to_string()
}

fn captions_name() -> String {
    ng::stage2::KIND_CAPTION_OVERLAY.to_string()
}

fn files_name() -> String {
    astarot_i18n::keys::io_flow::STOP_FILES.to_string()
}

/// The words under the icons: why `name` does not turn on.
fn told(name: &str, reason: &str) -> String {
    astarot_i18n::tr!(companion::NAMED_REASON, name = name, reason = reason).to_string()
}

fn open_page(page: PageId) -> String {
    astarot_i18n::tr!(main_page_text::feature_settings::OPEN_PAGE, page = page.label().to_string()).to_string()
}

impl Stage {
    /// The inputs and the outputs, by the names of their icons.
    fn icons(&self) -> Vec<String> {
        let mut known: Vec<String> = SHOWN.map(name).to_vec();
        known.extend([chat_name(), captions_name(), files_name()]);
        self.names().into_iter().filter(|(role, name)| *role == Role::Button && known.contains(name)).map(|(_, name)| name).collect()
    }

    fn icon(&self, name: &str) -> Node {
        self.node(Role::Button, name)
    }

    /// What assistive technology reads after the name: the second line of the tooltip.
    fn state(&self, name: &str) -> String {
        self.icon(name).description().unwrap_or_default().to_owned()
    }
}

#[test]
fn the_icons_go_from_the_inputs_to_the_outputs_under_their_names_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = with_switches(six());
        assert_eq!(stage.icons(), SHOWN.map(name), "{language}");
        (stage.app.chat, stage.app.captions) = (Some(ChatView { on: Ok(true), asked: None, refusal: None }), Some(false));
        stage.frames(3);
        let mut all = SHOWN.map(name).to_vec();
        all.insert(4, chat_name());
        all.push(captions_name());
        assert_eq!(stage.icons(), all, "{language}");
        // No words but those of the tooltips: a switch and a name for each took the whole panel.
        assert_eq!(stage.switches(), [""; 0], "{language}");
    }
}

#[test]
fn an_icon_shows_the_reported_state_and_asks_for_its_toggle() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut switches = six();
    switches[0].on = true;
    switches[4].on = true;
    let mut stage = with_switches(switches);
    let (translation, listening) = (name(Feature::Translation), name(Feature::Listening));
    assert_eq!((stage.icon(&translation).toggled(), stage.state(&translation).as_str()), (Some(Toggled::True), "On"));
    assert_eq!((stage.icon(&listening).toggled(), stage.state(&listening).as_str()), (Some(Toggled::False), "Off"));

    stage.click(Role::Button, &listening);
    assert_eq!(stage.take_asked(), [PanelAction::Toggle(Feature::Listening)]);
    // The press changes nothing by itself: the icon shows the core's state.
    assert_eq!(stage.icon(&listening).toggled(), Some(Toggled::False));

    // By the keyboard, which opens its tooltip, and turning off what is on.
    stage.tab_to(Role::Button, &translation);
    assert_eq!(stage.tooltip(), Some(format!("{translation}\nOn")));
    stage.key(Key::Space);
    assert_eq!(stage.take_asked(), [PanelAction::Toggle(Feature::Translation)]);
}

/// CPUI's toggle paints an opaque ground under the pointer, which hid the half of the icon it lay
/// over.
#[test]
fn the_icon_stays_whole_under_the_pointer_and_while_it_is_on() {
    let _language = astarot_i18n::testing::use_language("en");
    for on in [false, true] {
        let mut switches = six();
        switches[1].on = on;
        let mut stage = with_switches(switches);
        let r = stage.rect(Role::Button, &name(Feature::MicInput));
        // Pixels that stand out from the ground, by the half of the icon they are in.
        let ink = |stage: &Stage| {
            [0.0, 0.5].map(|half| {
                let part = Rect::new(r.x + 3.0 + (r.w - 6.0) * half, r.y + 3.0, (r.w - 6.0) * 0.5, r.h - 6.0);
                let pixels = stage.pixels_in(part);
                let light = |[r, g, b]: [u8; 3]| i32::from(r) + i32::from(g) + i32::from(b);
                let ground = pixels.iter().map(|&px| light(px)).min().unwrap();
                pixels.iter().filter(|&&px| light(px) - ground > 120).count()
            })
        };
        let rest = ink(&stage);
        assert!(rest.iter().all(|half| *half > 8), "on {on}: {rest:?}");
        stage.ctx.input.pointer = Some((r.x + r.w / 2.0, r.y + r.h / 2.0));
        stage.frames(20);
        let under = ink(&stage);
        assert!(under.iter().zip(rest).all(|(now, before)| now * 10 >= before * 7), "on {on}: {rest:?} became {under:?}");
    }
}

#[test]
fn changing_the_log_folder_blocks_new_capture_but_allows_stop_and_cancel() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = with_switches(six());
    stage.app.message = Some(MessageView { waiting_for_logs: true, rules: SendRules::default(), sending: false, failure: None });
    stage.frames(3);
    for feature in Feature::ALL {
        let capture = matches!(feature, Feature::MicInput | Feature::Listening | Feature::ChatReading);
        assert_eq!(stage.icon(&name(feature)).is_disabled(), capture, "{feature:?}");
        assert_eq!(stage.state(&name(feature)) == astarot_i18n::keys::cpui::LOG_FOLDER_CAPTURE_PENDING.to_string(), capture, "{feature:?}");
    }
    for view in &mut stage.app.switches {
        if view.feature == Feature::MicInput {
            view.pending = true;
            view.starting = true;
        } else {
            view.on = true;
        }
    }
    stage.frames(3);
    for feature in [Feature::MicInput, Feature::Listening, Feature::ChatReading] {
        assert!(!stage.icon(&name(feature)).is_disabled());
        stage.tab_to(Role::Button, &name(feature));
        stage.key(Key::Space);
        stage.click(Role::Button, &name(feature));
        assert_eq!(stage.take_asked(), [PanelAction::Toggle(feature), PanelAction::Toggle(feature)]);
    }
}

#[test]
fn an_icon_on_its_way_takes_no_press_unless_its_start_can_be_taken_back() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut switches = six();
    switches[2].pending = true;
    (switches[1].pending, switches[1].starting) = (true, true);
    // Text to speech is on and its stop is on its way: a stop cannot be taken back.
    (switches[4].on, switches[4].pending) = (true, true);
    let mut stage = with_switches(switches);
    assert!(stage.icon(&name(Feature::Listening)).is_disabled());
    assert!(stage.icon(&name(Feature::Tts)).is_disabled(), "no second stop while the first is answered");
    assert_eq!(stage.state(&name(Feature::Tts)), astarot_i18n::keys::cpui::safeguard::STOPPING.to_string());
    // Mic input's start can be taken back while it is on its way.
    assert_eq!(stage.state(&name(Feature::MicInput)), astarot_i18n::keys::cpui::safeguard::STARTING.to_string());
    stage.click(Role::Button, &name(Feature::MicInput));
    assert_eq!(stage.take_asked(), [PanelAction::Toggle(Feature::MicInput)]);
}

#[test]
fn an_icon_that_needs_setup_says_why_and_its_press_shows_where() {
    let _language = astarot_i18n::testing::use_language("en");
    let block = Block { reason: "ocr_models".into(), action: Some("ocr_models".into()), missing: Vec::new(), budget: None };
    let ocr = name(Feature::ChatReading);
    // At the panel's own size, where the workflows scroll, and in one that scrolls as a whole.
    for height in [520.0, 390.0, 240.0] {
        let mut switches = six();
        switches[3].block = Some(block.clone());
        let mut stage = Stage::sized(VoiceState::default(), 340.0, height, 100);
        stage.app.switches = switches;
        stage.frames(3);
        assert!(!stage.icon(&ocr).is_disabled(), "it stays pressable, so that it can say where to go");
        assert_eq!(stage.state(&ocr), block.words());
        assert!(!stage.says(&told(&ocr, &block.words())), "nothing under the icons before the press");
        stage.tab_to(Role::Button, &ocr);
        stage.key(Key::Space);
        assert_eq!(stage.take_asked(), [PanelAction::Toggle(Feature::ChatReading)]);

        // The host shows the reason of the one that was pressed.
        stage.app.explained = Some(Feature::ChatReading);
        stage.frames(3);
        assert!(stage.says(&told(&ocr, &block.words())), "{:?}", stage.names());
        // The keyboard is where it was, and goes on to the link, also where the panel scrolls.
        assert_eq!(stage.focused(), Some((Role::Button, ocr.clone())), "at height {height}");
        stage.tab_to(Role::Button, "Open Chat reading (OCR) settings");
        stage.key(Key::Enter);
        assert_eq!(stage.take_asked(), [PanelAction::OpenSettingsPage(PageId::Ocr)], "at height {height}");
    }
}

#[test]
fn mic_input_says_what_it_is_doing_and_that_it_stays_on_while_muted() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut switches = six();
    switches[1].on = true;
    switches[1].status = Some(astarot_i18n::keys::realtime::STATE_HEARING);
    let mut stage = with_switches(switches.clone());
    let mic = name(Feature::MicInput);
    assert_eq!(stage.state(&mic), "Hearing the microphone");

    switches[1].status = Some(astarot_i18n::keys::main_page::MIC_INPUT_MUTED);
    stage.app.switches = switches;
    stage.app.voice = muted("muted");
    stage.frames(3);
    assert_eq!(stage.state(&mic), "Still on while muted");
    assert_eq!(stage.icon(&mic).toggled(), Some(Toggled::True), "Mute turns nothing off");
}

#[test]
fn a_refusal_is_said_under_the_icons_with_its_name_and_one_without_a_feature_above_them() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = Stage::sized(VoiceState::default(), 300.0, 520.0, 100);
        stage.app.switches = six();
        stage.frames(3);
        let (mic, open) = (name(Feature::MicInput), open_page(PageId::Transcription));
        stage.tab_to(Role::Button, &mic);
        let reason = astarot_i18n::keys::realtime_toggle::REALTIME_MODELS_UNAVAILABLE.to_string();
        let refusal = |feature| PanelRefusal { feature, words: reason.clone(), page: Some(PageId::Transcription) };
        stage.app.switch_refusal = Some(refusal(Some(Feature::MicInput)));
        stage.frames(3);
        assert!(stage.says(&told(&mic, &reason)), "{language}");
        assert_eq!(stage.state(&mic), reason);
        let (icon, way) = (stage.rect(Role::Button, &mic), stage.rect(Role::Button, &open));
        assert!(icon.y + icon.h <= way.y && way.x >= 0.0 && way.x + way.w <= 300.0, "{language}: {icon:?} {way:?}");
        stage.app.switch_refusal = Some(refusal(None));
        stage.frames(3);
        let (icon, way) = (stage.rect(Role::Button, &mic), stage.rect(Role::Button, &open));
        assert!(way.y < icon.y, "{language}: {way:?} {icon:?}");
        // The keyboard stays on the icon that was pressed.
        stage.key(Key::Space);
        assert_eq!(stage.take_asked(), [PanelAction::Toggle(Feature::MicInput)]);
        stage.tab_to(Role::Button, &open);
        stage.key(Key::Space);
        assert_eq!(stage.take_asked(), [PanelAction::OpenSettingsPage(PageId::Transcription)]);

        // Nothing is pressable before the core is ready.
        stage.app.ready = false;
        stage.frames(3);
        assert!(SHOWN.iter().all(|feature| stage.icon(&name(*feature)).is_disabled()), "{language}");
    }
}

/// Messages leave the PC here, so nothing on the panel stands in for the consent.
#[test]
fn sending_to_vrchat_is_turned_on_here_only_after_it_was_agreed_to_elsewhere() {
    use astarot_i18n::keys::config_page::others::send_message_to_vrc;
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = plan_stage(340.0, 520.0);
        let chat = chat_name();
        let set = |stage: &mut Stage, on, asked, refusal| {
            stage.app.chat = Some(ChatView { on, asked, refusal });
            stage.frames(3);
        };
        set(&mut stage, Err(ChatBlock::NotUsed), None, None);
        assert!(stage.find(Role::Button, &chat).is_none(), "{language}: the workflow sends nothing there");

        let setting = astarot_i18n::tr!(companion::CHAT_FIRST, setting = send_message_to_vrc::LABEL.to_string()).to_string();
        let node = astarot_i18n::tr!(companion::CHAT_NODE_FIRST, name = chat.as_str()).to_string();
        let to_graph = astarot_i18n::keys::io_flow::OPEN_IN_GRAPH.to_string();
        for (block, reason, link, leads) in [
            (ChatBlock::Setting, setting, open_page(PageId::Vrchat), PanelAction::OpenSettingsPage(PageId::Vrchat)),
            (ChatBlock::Node, node, to_graph, PanelAction::OpenInGraph(0)),
        ] {
            set(&mut stage, Err(block), None, None);
            assert_eq!(stage.icon(&chat).toggled(), Some(Toggled::False), "{language}: {block:?}");
            assert_eq!(stage.state(&chat), reason);
            stage.click(Role::Button, &chat);
            assert_eq!(stage.take_asked(), [], "{language}: {block:?}: a press asks the core for nothing");
            assert!(stage.says(&told(&chat, &reason)), "{language}: {:?}", stage.names());
            stage.click(Role::Button, &link);
            assert_eq!(stage.take_asked(), [leads]);
            // Another press puts the reason away.
            stage.click(Role::Button, &chat);
            assert!(!stage.says(&told(&chat, &reason)) && stage.take_asked().is_empty(), "{language}: {block:?}");
        }

        for on in [false, true] {
            set(&mut stage, Ok(on), None, None);
            assert_eq!(stage.icon(&chat).toggled(), Some(Toggled::from(on)));
            stage.click(Role::Button, &chat);
            assert_eq!(stage.take_asked(), [PanelAction::ToggleChat]);
            set(&mut stage, Ok(on), Some(!on), None);
            assert!(stage.icon(&chat).is_disabled(), "{language}: its answer is awaited");
        }
        set(&mut stage, Ok(false), None, Some("refused, in words"));
        assert!(stage.says(&told(&chat, "refused, in words")) && !stage.icon(&chat).is_disabled());
    }
}

#[test]
fn the_icons_fit_narrow_and_scaled_panels_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        for (width, height, scaling) in [(280.0, 240.0, 100), (340.0, 520.0, 100), (340.0, 420.0, 150), (280.0, 300.0, 200)] {
            let mut stage = plan_stage_at(width, height, scaling);
            stage.app.chat = Some(ChatView { on: Ok(true), asked: None, refusal: None });
            // The files are there with every other one while a save goes on.
            stage.projects().saving = Some(1);
            stage.frames(3);
            let icons = stage.icons();
            assert_eq!(icons.len(), 9, "{language}: {icons:?}");
            let least = 24.0 * scaling as f32 / 100.0;
            // Accessibility bounds are clipped to the scroll viewport. Measure each
            // target after Tab reveals it, comparing neighbours at the same scroll offset.
            for icon in &icons {
                stage.tab_to(Role::Button, icon);
                let r = stage.rect(Role::Button, icon);
                let at = format!("{language} {width}x{height} at {scaling}%: {icon} {r:?}");
                assert!(r.w >= least && r.h >= least && r.x >= 0.0 && r.x + r.w <= width + 0.5, "{at}");
                assert!(r.y >= 0.0 && r.y + r.h <= height + 0.5, "{at}");
                for other in icons.iter().filter(|other| *other != icon) {
                    let o = stage.rect(Role::Button, other);
                    assert!(r.x >= o.x + o.w || o.x >= r.x + r.w || r.y >= o.y + o.h || o.y >= r.y + r.h, "{at} overlaps {other}: {o:?}");
                }
            }
        }
    }
}

// ---- The message box ----

fn with_message(rules: SendRules) -> Stage {
    let mut stage = Stage::new(VoiceState::default());
    stage.app.message = Some(MessageView { waiting_for_logs: false, rules, sending: false, failure: None });
    stage.frames(3);
    stage
}

fn field_name() -> String {
    astarot_i18n::keys::studio::MESSAGE_INPUT.to_string()
}

fn send_name() -> String {
    astarot_i18n::keys::studio::SEND_MESSAGE.to_string()
}

fn type_in(stage: &mut Stage, text: &str) {
    stage.tab_to(Role::TextInput, &field_name());
    stage.ctx.input.text.push_str(text);
    stage.frames(3);
}

#[test]
fn committing_a_composition_does_not_submit_the_message() {
    let mut stage = with_message(SendRules::default());
    type_in(&mut stage, "hello");
    stage.take_asked();
    stage.ctx.input.preedit = "へ".into();
    stage.frames(1);
    stage.ctx.input.preedit.clear();
    stage.key(Key::Enter);
    assert!(stage.take_asked().is_empty());
    assert!(stage.app.draft.starts_with("hello"));
}

#[test]
fn enter_and_the_button_both_ask_to_send_what_is_typed() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = with_message(SendRules::default());
        type_in(&mut stage, "hello");
        assert_eq!(stage.app.draft, "hello", "{language}");
        assert_eq!(stage.take_asked(), [PanelAction::MessageEdited], "{language}: typing is told, nothing is sent");
        stage.key(Key::Enter);
        assert_eq!(stage.take_asked(), [PanelAction::SendMessage], "{language}");
        stage.click(Role::Button, &send_name());
        let asked = stage.take_asked();
        assert!(asked.contains(&PanelAction::SendMessage), "{language}: {asked:?}");
    }
}

#[test]
fn a_pending_log_destination_keeps_the_draft_and_blocks_sending() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = with_message(SendRules::default());
    stage.app.message.as_mut().unwrap().waiting_for_logs = true;
    stage.frames(3);
    type_in(&mut stage, "draft");
    stage.take_asked();
    stage.key(Key::Enter);
    assert!(stage.node(Role::Button, &send_name()).is_disabled());
    assert_eq!(stage.app.draft, "draft");
    assert!(stage.take_asked().is_empty());
    stage.app.message.as_mut().unwrap().waiting_for_logs = false;
    stage.frames(3);
    assert!(stage.take_asked().is_empty());
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [PanelAction::SendMessage]);
}

#[test]
fn enter_does_not_send_where_the_settings_leave_sending_to_the_button() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = with_message(SendRules { enter_sends: false, ..SendRules::default() });
    type_in(&mut stage, "hello");
    stage.take_asked();
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [], "Enter sends nothing");
    stage.click(Role::Button, &send_name());
    assert!(stage.take_asked().contains(&PanelAction::SendMessage));
}

#[test]
fn a_hidden_button_leaves_enter_and_no_second_message_goes_while_one_is_on_its_way() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = with_message(SendRules { show_button: false, ..SendRules::default() });
    assert!(stage.find(Role::Button, &send_name()).is_none());
    type_in(&mut stage, "hello");
    stage.take_asked();
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [PanelAction::SendMessage]);

    // The host says a message is on its way: Enter and the button send no other.
    stage.app.message = Some(MessageView { waiting_for_logs: false, rules: SendRules::default(), sending: true, failure: None });
    stage.frames(3);
    assert!(stage.node(Role::Button, &send_name()).is_disabled());
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), []);
}

#[test]
fn the_notice_shows_one_past_144_and_does_not_hold_the_send_back() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = with_message(SendRules::default());
    let notice = "VRChat's chatbox shows up to 144 characters";
    type_in(&mut stage, &"a".repeat(144));
    assert!(!stage.says(notice), "144 is still within the chatbox");
    stage.ctx.input.text.push('b');
    stage.frames(3);
    assert!(stage.says(notice), "{:?}", stage.names());
    assert!(stage.says("145 / 144"), "{:?}", stage.names());
    stage.take_asked();
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [PanelAction::SendMessage], "a long message is still sent");
}

#[test]
fn leaving_the_box_is_told_and_escape_in_the_box_does_not_close_the_panel() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = with_message(SendRules::default());
    type_in(&mut stage, "hello");
    stage.take_asked();
    stage.key(Key::Tab);
    assert_eq!(stage.take_asked(), [PanelAction::MessageLeft], "so that the typing indicator goes");

    stage.tab_to(Role::TextInput, &field_name());
    stage.take_asked();
    stage.key(Key::Escape);
    assert!(!stage.take_asked().contains(&PanelAction::Close), "Escape is the field's own key there");
}

#[test]
fn a_message_that_was_not_sent_is_said_above_the_box() {
    let mut stage = with_message(SendRules::default());
    stage.app.message = Some(MessageView { waiting_for_logs: false, rules: SendRules::default(), sending: false, failure: Some("not sent, in words") });
    stage.frames(3);
    assert!(stage.says("not sent, in words"));
}

#[test]
fn the_message_box_fits_narrow_and_scaled_panels_and_is_reached_by_tab() {
    for (width, height, scaling) in [(280.0, 240.0, 100), (340.0, 420.0, 150), (280.0, 300.0, 200)] {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut stage = Stage::sized(VoiceState::default(), width, height, scaling);
        stage.app.switches = six();
        stage.app.message = Some(MessageView { waiting_for_logs: false, rules: SendRules::default(), sending: false, failure: None });
        for empty in ["", "  "] {
            stage.app.draft = empty.into();
            stage.frames(3);
            assert!(stage.node(Role::Button, &send_name()).is_disabled());
        }
        stage.app.draft = "hello".into();
        stage.frames(3);
        for (role, name) in [(Role::TextInput, field_name()), (Role::Button, send_name())] {
            stage.tab_to(role, &name);
            let rect = stage.rect(role, &name);
            let at = format!("{width}x{height} at {scaling}%: {name} {rect:?}");
            assert!(rect.w > 0.0 && rect.x >= 0.0 && rect.x + rect.w <= width + 0.5, "{at}");
            assert!(rect.y >= 0.0 && rect.y + rect.h <= height + 0.5, "{at}");
        }
    }
}
#[test]
fn tab_goes_round_a_low_panel_from_its_last_control_to_its_first_and_back() {
    let _language = astarot_i18n::testing::use_language("en");
    // Low enough that the first and the last control are never in view together.
    let mut stage = Stage::sized(VoiceState::default(), 340.0, 240.0, 100);
    stage.app.switches = six();
    stage.app.message = Some(MessageView { waiting_for_logs: false, rules: SendRules::default(), sending: false, failure: None });
    stage.frames(3);
    let (first, last) = (mute_name(), companion::QUIT.to_string());
    stage.tab_to(Role::Button, &last);
    let quit = stage.rect(Role::Button, &last);
    assert!(quit.y >= 0.0 && quit.y + quit.h <= 240.5, "the last control is in view: {quit:?}");
    // On: the first control, which was scrolled away.
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some((Role::Button, first.clone())));
    let mute = stage.rect(Role::Button, &first);
    assert!(mute.y >= 0.0 && mute.y + mute.h <= 240.5, "the first control came into view: {mute:?}");
    // And back: Shift+Tab from the first lands on the last.
    stage.ctx.input.shift = true;
    stage.ctx.input.keys.push(Key::Tab);
    stage.frames(1);
    stage.ctx.input.shift = false;
    stage.frames(3);
    assert_eq!(stage.focused(), Some((Role::Button, last)));
}
#[test]
fn while_the_core_starts_the_panel_says_so_and_how_far_it_has_come() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = with_switches(six());
        stage.app.ready = false;
        stage.frames(3);
        let status = astarot_i18n::keys::studio::STARTUP_STATUS.to_string();
        assert!(stage.says(&status), "{language}");
        // Nothing is said of the steps before the core's first report.
        assert!(stage.nodes().iter().all(|(_, n)| n.role() != Role::ProgressIndicator), "{language}");
        stage.app.startup_step = Some(3);
        stage.frames(3);
        let step = astarot_i18n::keys::studio::STARTUP_STEP.message().arg("step", 3).arg("total", 4).to_string();
        assert!(stage.says(&step), "{language}: {:?}", stage.names());
        let bar = stage.nodes().into_iter().find(|(_, n)| n.role() == Role::ProgressIndicator).map(|(_, n)| n).expect("the progress");
        assert_eq!(bar.label(), Some(astarot_i18n::keys::studio::STARTUP_LABEL.to_string().as_str()), "{language}");
        // Ready: the progress goes, and so do its words.
        stage.app.ready = true;
        stage.frames(3);
        assert!(!stage.says(&status), "{language}");
        // Ended instead: no progress either.
        stage.app.ready = false;
        stage.app.ended = true;
        stage.frames(3);
        assert!(!stage.says(&status), "{language}");
    }
}
#[test]
fn the_saved_phrases_are_buttons_named_by_what_a_press_sends() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = Stage::sized(VoiceState::default(), 340.0, 700.0, 100);
        // None while there is none: the panel has no heading for them.
        assert!(stage.find(Role::Group, &companion::SAVED_PHRASES.to_string()).is_none());
        stage.app.phrases = vec![
            PhraseButton { draft: false, waiting_for_logs: false, slot: "saved_phrase_1", label: "よろしくお願いします".into(), audio: false },
            PhraseButton { draft: false, waiting_for_logs: false, slot: "saved_phrase_3", label: "ありがとう".into(), audio: true },
        ];
        stage.frames(3);
        assert!(stage.find(Role::Group, &companion::SAVED_PHRASES.to_string()).is_some(), "{language}");
        let first = astarot_i18n::tr!(companion::SAVED_PHRASE_SEND, number = 1, text = "よろしくお願いします").to_string();
        let third = astarot_i18n::tr!(companion::SAVED_PHRASE_SEND_AUDIO, number = 3, text = "ありがとう").to_string();
        stage.take_asked();
        stage.click(Role::Button, &third);
        assert_eq!(stage.take_asked(), [PanelAction::SendPhrase("saved_phrase_3")], "{language}");
        // By the keyboard too.
        stage.tab_to(Role::Button, &first);
        stage.key(Key::Enter);
        assert!(stage.take_asked().contains(&PanelAction::SendPhrase("saved_phrase_1")), "{language}");
        stage.app.phrases[0].waiting_for_logs = true;
        stage.frames(3);
        assert!(stage.node(Role::Button, &first).is_disabled());
        assert!(!stage.node(Role::Button, &third).is_disabled());
        // Before the core is ready nothing is sent.
        stage.app.ready = false;
        stage.frames(3);
        assert!(stage.node(Role::Button, &first).is_disabled());
    }
}
#[test]
fn a_phrase_too_long_for_its_row_is_whole_in_its_tooltip() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::sized(VoiceState::default(), 340.0, 700.0, 100);
    let long = "This phrase is far too long to stand on one line of a panel that is 340 pixels wide";
    let phrase = |slot, label: &str| PhraseButton { draft: false, waiting_for_logs: false, slot, label: label.into(), audio: false };
    stage.app.phrases = vec![phrase("saved_phrase_1", long), phrase("saved_phrase_2", "Thanks")];
    stage.frames(3);
    for (number, text, tip) in [(1, long, Some(long)), (2, "Thanks", None)] {
        let said = astarot_i18n::tr!(companion::SAVED_PHRASE_SEND, number = number, text = text).to_string();
        stage.tab_to(Role::Button, &said);
        stage.frames(60);
        assert_eq!(stage.tooltip().as_deref(), tip);
        let row = stage.rect(Role::Button, &said);
        assert!(row.x >= 0.0 && row.x + row.w <= 340.0, "{row:?}");
    }
}

#[test]
fn eight_phrases_scroll_with_the_workflows_and_the_foot_stays_in_reach() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::sized(VoiceState::default(), 340.0, 420.0, 100);
    stage.app.phrases = (1..=8)
        .map(|number| PhraseButton { draft: false, waiting_for_logs: false, slot: ["saved_phrase_1", "saved_phrase_2", "saved_phrase_3", "saved_phrase_4", "saved_phrase_5", "saved_phrase_6", "saved_phrase_7", "saved_phrase_8"][number - 1], label: format!("Phrase {number}"), audio: false })
        .collect();
    stage.frames(3);
    // The foot is inside the window, under the phrases.
    let quit = stage.rect(Role::Button, &companion::QUIT.to_string());
    assert!(quit.y + quit.h <= 420.0, "{quit:?}");
    // And Tab reaches it.
    stage.tab_to(Role::Button, &companion::QUIT.to_string());
}

#[test]
fn the_keyboard_stays_on_its_phrase_when_one_before_it_goes() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = Stage::sized(VoiceState::default(), 340.0, 700.0, 100);
    let phrase = |slot: &'static str, label: &str| PhraseButton { draft: false, waiting_for_logs: false, slot, label: label.into(), audio: false };
    stage.app.phrases = vec![phrase("saved_phrase_1", "One"), phrase("saved_phrase_2", "Two"), phrase("saved_phrase_3", "Three")];
    stage.frames(3);
    let two = astarot_i18n::tr!(companion::SAVED_PHRASE_SEND, number = 2, text = "Two").to_string();
    stage.tab_to(Role::Button, &two);
    // Phrase 1 is emptied in the settings: it leaves the panel.
    stage.app.phrases.remove(0);
    stage.frames(3);
    stage.take_asked();
    stage.key(Key::Enter);
    assert_eq!(stage.take_asked(), [PanelAction::SendPhrase("saved_phrase_2")]);
}

#[test]
fn talk_ai_controls_are_keyboard_accessible_and_separate_from_speech() {
    use astarot_platform::TalkAction;
    use astarot_ui::core_link::talk_ai::{Mode, Phase, Snapshot};
    use astarot_i18n::keys::{talk_ai, config_page::hotkeys};
    for language in ["en", "ja"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = Stage::sized(speaking(1), 300., 500., 100);
        let generation = astarot_platform::TalkTarget::allocate().unwrap();
        stage.app.talk = Some(Snapshot {
            generation, mode: Some(Mode::Direct), phase: Phase::Ready, session_id: Some(4),
            sending_audio: true, manual_turns: true, ..Default::default()
        });
        stage.frames(3);
        for (label, action) in [
            (talk_ai::STOP, TalkAction::Stop),
            (talk_ai::INTERRUPT, TalkAction::Interrupt),
            (talk_ai::END_TURN, TalkAction::EndTurn),
        ] {
            stage.tab_to(Role::Button, &label.to_string());
            stage.key(Key::Enter);
            assert_eq!(stage.take_asked(), [PanelAction::Talk(action, generation)]);
        }
        let view = stage.app.talk.as_mut().unwrap();
        view.mode = Some(Mode::Proxy);
        view.proxy_state = Some("yielded".into());
        view.control_error = Some("talk_proxy_disabled".into());
        stage.frames(3);
        let reason = talk_ai::band::PROXY_OFF.to_string();
        assert!(stage.says(&reason));
        stage.app.talk.as_mut().unwrap().control_error = None;
        stage.frames(3);
        assert!(!stage.says(&reason));
        assert!(stage.find(Role::Button, &talk_ai::END_TURN.to_string()).is_none());
        assert!(stage.find(Role::Button, &talk_ai::proxy::STOP.to_string()).is_some());
        stage.tab_to(Role::Button, &hotkeys::talk_ai_resume::LABEL.to_string());
        stage.key(Key::Enter);
        assert_eq!(stage.take_asked(), [PanelAction::Talk(TalkAction::Resume, generation)]);
    }
}

#[test]
fn talk_ai_panel_keeps_sending_status_until_the_core_confirms_the_end() {
    use astarot_i18n::keys::talk_ai::{self, band};
    use astarot_ui::core_link::talk_ai::{Mode, Phase, Snapshot};

    let _language = astarot_i18n::testing::use_language("ja");
    for mode in [Mode::Direct, Mode::Proxy] {
        let mut stage = Stage::new(VoiceState::default());
        stage.app.switches = six();
        let direct = mode == Mode::Direct;
        let stop = if direct { talk_ai::STOP } else { talk_ai::proxy::STOP }.to_string();
        stage.app.talk = Some(Snapshot {
            generation: astarot_platform::TalkTarget::allocate().unwrap(),
            mode: Some(mode),
            phase: Phase::Stopping,
            session_id: Some(42),
            provider_name: Some("Example".into()),
            sending_audio: direct,
            sending_screen: direct,
            share_output: true,
            proxy_state: (!direct).then(|| "answering".into()),
            ..Default::default()
        });
        stage.frames(3);
        assert!(stage.says(&band::ENDING.to_string()));
        assert!(stage.says(&band::OUTPUT_ON.to_string()));
        if direct {
            assert!(stage.says(&band::AUDIO_ON.to_string()));
            assert!(stage.says(&band::SCREEN_ON.to_string()));
        } else {
            assert!(stage.says(&band::PROXY_TEXT.to_string()));
        }
        assert!(stage.find(Role::Button, &stop).is_none());
        stage.app.talk.as_mut().unwrap().error = Some("talk_request_failed".into());
        stage.frames(3);
        assert!(stage.says(&band::RETRY.to_string()));
        assert!(stage.find(Role::Button, &stop).is_some());

        stage.app.talk = Some(Snapshot::default());
        stage.frames(3);
        assert!(!stage.says("Example"));
        assert!(!stage.says(&band::OUTPUT_ON.to_string()));
        assert!(stage.find(Role::Button, &stop).is_none());
    }
}

/// The default workflow of new settings, `change`d first.
fn default_plan(change: impl FnOnce(&astarot_core::config::Config)) -> astarot_core::controller::messages::plan::Project {
    use astarot_core::config::{Config, Environment, Platform, secrets::MemoryStore};
    let dir = tempfile::tempdir().unwrap();
    let config = Config::open_with(Environment {
        version: "0.0.0".into(), state_dir: dir.path().into(), app_dir: dir.path().into(),
        data_dir: dir.path().into(), platform: Platform::current(), compute_devices: vec![Environment::cpu_device()],
        devices: None, websocket_token: None,
    }, MemoryStore::new());
    change(&config);
    astarot_core::controller::messages::plan::Project::from_config(&config)
}

/// The default workflow of new settings, with nothing on.
fn workflows() -> WorkflowsView {
    WorkflowsView {
        projects: Projects {
            default_deleted: false,
            default: default_plan(|_| ()), active: None, local_stands_in: false, saved: vec![], saving: None, file_updates: vec![], file_finished: None, share_failed: false, saving_notice: None,
            warning_ids: vec![], incomplete: false, epoch: 0, problems: vec![], file_problems: vec![], preview: None, prepared: None,
            recording: false, busy: false, stopping: false, last_stop: None, notice: None,
        },
        audience: LiveAudienceSummary::default(),
        running: None,
        offline: false,
    }
}

/// The panel of a core that has its workflows, on the default one.
fn plan_stage(width: f32, height: f32) -> Stage {
    plan_stage_at(width, height, 100)
}

fn plan_stage_at(width: f32, height: f32, scaling: i64) -> Stage {
    let mut stage = Stage::sized(VoiceState::default(), width, height, scaling);
    stage.app.switches = six();
    stage.app.captions = Some(false);
    stage.app.workflows = Some(workflows());
    stage.frames(3);
    stage
}

impl Stage {
    fn workflows(&mut self) -> &mut WorkflowsView {
        self.app.workflows.as_mut().expect("the workflows")
    }

    fn projects(&mut self) -> &mut Projects {
        &mut self.workflows().projects
    }

    /// Saves a workflow of `template` under `name`, and answers its number.
    fn save(&mut self, name: &str, template: WorkflowTemplate) -> u64 {
        let projects = self.projects();
        let mut project = projects.default.duplicate(name.into());
        project.id = projects.saved.len() as u64 + 1;
        project.revision = 1;
        project.graph = template.build_graph("1");
        // Sending to VRChat waits for its own confirmation, and has no switch here.
        for node in project.graph.nodes.clone().iter().filter(|node| node.kind != "core.chatbox") {
            project.graph.set_node_enabled(&node.id, true).expect("a node of its own");
        }
        projects.saved.push(project);
        projects.saved.len() as u64
    }

    fn apply(&mut self, id: u64) {
        let projects = self.projects();
        projects.active = projects.saved.iter().find(|project| project.id == id).cloned();
    }

    /// The workflows, each with its switch.
    fn switches(&self) -> Vec<String> {
        self.names().into_iter().filter(|(role, _)| *role == Role::Switch).map(|(_, name)| name).collect()
    }
}

fn default_name() -> String {
    astarot_i18n::keys::node_graph::sidebar::DEFAULT_NAME.to_string()
}

#[test]
fn the_panel_has_an_icon_for_each_input_and_output_that_the_workflow_uses() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = plan_stage(340., 520.);
        stage.app.chat = Some(ChatView { on: Err(ChatBlock::NotUsed), asked: None, refusal: None });
        let listed = |features: &[Feature]| {
            let mut listed: Vec<String> = features.iter().map(|feature| name(*feature)).collect();
            listed.push(captions_name());
            listed
        };
        // The default workflow is what the settings are: it has all of them.
        assert_eq!((stage.switches(), stage.icons()), (vec![default_name()], listed(&SHOWN)), "{language}");

        let (words, speech) = (stage.save("Words", WorkflowTemplate::CaptionOnly), stage.save("Speech", WorkflowTemplate::CaptionAndSpeech));
        stage.apply(words);
        stage.frames(3);
        assert_eq!((stage.switches(), stage.icons()), (vec!["Words".into()], listed(&[Feature::MicInput, Feature::Translation])), "{language}");
        stage.apply(speech);
        stage.frames(3);
        assert_eq!((stage.switches(), stage.icons()), (vec!["Speech".into()], listed(&[Feature::MicInput, Feature::Translation, Feature::Tts])), "{language}");
        // A node that is off in the graph does nothing to turn on.
        assert!(stage.projects().active.as_mut().unwrap().graph.set_node_enabled("tpl.voicevox", false).unwrap());
        stage.app.captions = None;
        stage.frames(3);
        assert_eq!(stage.icons(), [name(Feature::MicInput), name(Feature::Translation)], "{language}");
    }
}

#[test]
fn what_is_on_beside_the_workflow_can_be_turned_off_from_the_panel_too() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = plan_stage(340., 520.);
    let words = stage.save("Words", WorkflowTemplate::CaptionOnly);
    stage.apply(words);
    stage.frames(3);
    let listening = name(Feature::Listening);
    assert!(stage.find(Role::Button, &listening).is_none());
    stage.app.switches.iter_mut().find(|switch| switch.feature == Feature::Listening).unwrap().on = true;
    stage.frames(3);
    stage.click(Role::Button, &listening);
    assert_eq!(stage.take_asked(), [PanelAction::Toggle(Feature::Listening)]);
    // So is why one that a hotkey pressed did not start.
    stage.app.switches = six();
    stage.app.switch_refusal = Some(PanelRefusal { feature: Some(Feature::Rvc), words: "refused, in words".into(), page: None });
    stage.frames(3);
    assert!(stage.says(&told(&name(Feature::Rvc), "refused, in words")) && stage.icons().contains(&name(Feature::Rvc)));
    assert!(stage.find(Role::Button, &listening).is_none());
}

/// The tooltip of a row lay over the name of the one under it.
#[test]
fn the_rows_of_the_other_workflows_open_no_tooltip() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = plan_stage(340., 520.);
    for name in ["字幕だけ", "既定のワークフローのコピー", "取り込んだワークフロー"] {
        stage.save(name, WorkflowTemplate::CaptionOnly);
    }
    stage.frames(3);
    stage.click(Role::Button, &companion::OTHERS.to_string());
    for name in ["字幕だけ", "既定のワークフローのコピー"] {
        let switch = stage.rect(Role::Switch, name);
        stage.ctx.input.pointer = Some((60., switch.y + switch.h / 2.));
        stage.frames(60);
        assert_eq!(stage.tooltip(), None, "{name}");
        // Its number of nodes and its state are read after its name.
        assert!(stage.node(Role::Switch, name).description().is_some_and(|words| words.contains("オフ")), "{name}");
    }
}

#[test]
fn the_files_of_a_workflow_are_an_icon_that_opens_where_their_folder_is_chosen() {
    use astarot_i18n::keys::io_flow as words;
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = plan_stage(340., 520.);
    let files = files_name();
    // One that ended, or a workflow that could not be written out, tells nothing here.
    stage.projects().file_finished = Some("Saving finished (1)".into());
    stage.projects().notice = Some(words::FILE_ERROR);
    stage.projects().share_failed = true;
    stage.frames(3);
    assert!(stage.find(Role::Button, &files).is_none(), "the default saves none");
    let id = stage.save("Voice", WorkflowTemplate::CaptionAndSpeech);
    stage.projects().saved[0].files[0] = 1;
    stage.apply(id);
    stage.frames(3);
    assert_eq!(stage.state(&files), companion::FILES_OFF.to_string());
    let states = |stage: &mut Stage| {
        stage.click(Role::Button, &files);
        // Not a switch: a folder comes first, and Stop all ends a save with everything else.
        assert_eq!((stage.icon(&files).toggled(), stage.take_asked()), (None, vec![PanelAction::OpenFiles]));
        stage.state(&files)
    };
    assert_eq!(states(&mut stage), companion::FILES_OFF.to_string());
    stage.projects().saving = Some(1);
    stage.frames(3);
    assert_eq!(states(&mut stage), words::FILE_LIVE.to_string());
    assert!(!stage.node(Role::Button, &words::STOP_ALL.to_string()).is_disabled());

    // What went wrong shows with a workflow that saves nothing too.
    let projects = stage.projects();
    (projects.saving, projects.active, projects.incomplete) = (None, None, true);
    stage.frames(3);
    assert_eq!(states(&mut stage), words::FILE_INCOMPLETE.to_string());
    stage.projects().file_problems = vec!["A file has a gap.".into()];
    stage.frames(3);
    assert_eq!(states(&mut stage), "A file has a gap.");
}

/// At the size the panel opens with, on a PC where nothing is set up: the icons are in one line
/// and none is out of sight.
#[test]
fn the_panel_opens_with_every_icon_in_one_line() {
    let (width, height) = astarot_ui::settings::CONTROL_PANEL_SIZE;
    let block = Block { reason: "ocr_models".into(), action: Some("ocr_models".into()), missing: Vec::new(), budget: None };
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = plan_stage(width, height);
        stage.app.message = Some(MessageView { waiting_for_logs: false, rules: SendRules::default(), sending: false, failure: None });
        stage.app.chat = Some(ChatView { on: Err(ChatBlock::Setting), asked: None, refusal: None });
        for view in &mut stage.app.switches {
            view.block = Some(block.clone());
        }
        stage.projects().saving = Some(1);
        stage.frames(3);
        let field = stage.rect(Role::TextInput, &field_name());
        let rects: Vec<Rect> = stage.icons().iter().map(|icon| stage.rect(Role::Button, icon)).collect();
        assert_eq!(rects.len(), 9, "{language}");
        assert!(rects.iter().all(|r| r.y == rects[0].y && r.x + r.w <= width && r.y + r.h < field.y), "{language}: {rects:?} {field:?}");
    }
}

#[test]
fn a_workflow_is_turned_on_and_off_and_opened_in_the_graph_from_its_row() {
    use astarot_i18n::keys::io_flow as words;
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = plan_stage(300., 560.);
    let long = "日本語の長い会話用のワークフロー";
    let id = stage.save(long, WorkflowTemplate::CaptionOnly);
    stage.frames(3);
    let others = companion::OTHERS.to_string();
    let in_graph = |name: &str| format!("{} · {name}", words::OPEN_IN_GRAPH);
    stage.click(Role::Button, &in_graph(&default_name()));
    assert_eq!(stage.take_asked(), [PanelAction::OpenInGraph(0)]);
    assert!(stage.find(Role::Switch, long).is_none(), "closed until asked for");
    stage.tab_to(Role::Button, &others);
    stage.key(Key::Space);
    stage.tab_to(Role::Button, &in_graph(long));
    let rect = stage.rect(Role::Button, &in_graph(long));
    assert!(rect.x >= 0. && rect.x + rect.w <= 300., "{rect:?}");
    stage.key(Key::Space);
    assert_eq!(stage.take_asked(), [PanelAction::OpenInGraph(id)]);
    stage.key(Key::Tab);
    assert_eq!(stage.focused(), Some((Role::Switch, long.to_owned())));
    stage.key(Key::Space);
    let project = stage.projects().saved[0].clone();
    assert_eq!(stage.take_asked(), [PanelAction::ApplyProject(Box::new(project.clone()))]);
    assert_eq!(stage.node(Role::Switch, long).toggled(), Some(Toggled::False), "it shows what the core says");

    // It runs: its row heads the panel, with the way to turn it off, which asks first as Stop all.
    stage.apply(id);
    stage.workflows().running = Some(project);
    stage.workflows().audience.mic_live = true;
    stage.frames(3);
    assert_eq!(stage.switches()[0], long);
    assert_eq!(stage.node(Role::Switch, long).toggled(), Some(Toggled::True));
    stage.click(Role::Switch, long);
    assert_eq!(stage.take_asked(), [PanelAction::StopAll]);
    // The default one is among the others now.
    assert_eq!(stage.node(Role::Switch, &default_name()).toggled(), Some(Toggled::False));

    // While a workflow is on its way on or off, no other is asked for. A look at one can be.
    stage.projects().busy = true;
    stage.frames(3);
    assert!(stage.node(Role::Switch, long).is_disabled() && stage.node(Role::Switch, &default_name()).is_disabled());
    stage.click(Role::Button, &in_graph(long));
    assert_eq!(stage.take_asked(), [PanelAction::OpenInGraph(id)]);
    // Nor one with parts this version does not know.
    stage.projects().busy = false;
    stage.projects().active = None;
    stage.projects().saved[0].unresolved = vec!["future.node".into()];
    stage.workflows().running = None;
    stage.workflows().audience.mic_live = false;
    stage.frames(3);
    assert!(stage.node(Role::Switch, long).is_disabled());
    // Its file went. While it is on, it can still be turned off here.
    let lost = stage.projects().saved.remove(0);
    stage.projects().active = Some(lost.clone());
    stage.workflows().running = Some(lost);
    stage.workflows().audience.mic_live = true;
    stage.frames(3);
    assert_eq!(stage.switches()[0], long);
    stage.workflows().running = None;
    stage.workflows().audience.mic_live = false;
    stage.projects().active = None;
    stage.projects().saved.clear();
    stage.frames(3);
    assert!(stage.find(Role::Switch, long).is_none() && stage.find(Role::Button, &others).is_none());
}

#[test]
fn a_workflow_says_why_its_translator_is_not_the_one_in_the_settings() {
    use astarot_core::config::keys::SELECTED_TRANSLATION_ENGINES;
    use astarot_i18n::keys::io_flow as words;
    let _language = astarot_i18n::testing::use_language("en");
    let with_deepl = default_plan(|config| {
        let mut engines = config.read(SELECTED_TRANSLATION_ENGINES);
        engines.set("1", "DeepL_API");
        config.store_computed(SELECTED_TRANSLATION_ENGINES, engines);
    });
    let mut stage = plan_stage(340., 1200.);
    let mut other = with_deepl.duplicate("Other".into());
    other.id = 1;
    stage.projects().saved.push(other);
    stage.frames(3);
    let says = |stage: &Stage| [words::PROVIDER_CHANGED, words::LOCAL_STANDS_IN].map(|words| stage.says(&words.to_string()));
    assert_eq!(says(&stage), [false, false]);
    stage.click(Role::Button, &companion::OTHERS.to_string());
    assert_eq!(says(&stage), [true, false]);
    assert!(stage.node(Role::Switch, "Other").is_disabled());
    stage.apply(1);
    stage.projects().local_stands_in = true;
    stage.frames(3);
    assert_eq!(says(&stage), [false, true]);
}

#[test]
fn the_keyboard_goes_with_the_workflow_that_it_turned_on() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = plan_stage(340., 900.);
    let id = stage.save("Words", WorkflowTemplate::CaptionOnly);
    stage.frames(3);
    let others = companion::OTHERS.to_string();
    let its_switch = Some((Role::Switch, "Words".to_owned()));
    let turn_on = |stage: &mut Stage| {
        stage.tab_to(Role::Button, &others);
        if stage.find(Role::Switch, "Words").is_none() {
            stage.key(Key::Space);
        }
        stage.tab_to(Role::Switch, "Words");
        stage.key(Key::Space);
        // The switches wait while it starts.
        stage.projects().busy = true;
        stage.frames(3);
        stage.projects().busy = false;
    };
    // It did not start: the keyboard is where it was, and goes on from there.
    turn_on(&mut stage);
    stage.frames(3);
    assert_eq!(stage.focused(), its_switch);
    stage.key(Key::Tab);
    stage.frames(3);
    assert!(stage.focused() != its_switch, "{:?}", stage.focused());
    // It started, and its row is the first now.
    turn_on(&mut stage);
    stage.apply(id);
    stage.frames(3);
    assert_eq!((stage.switches()[0].as_str(), stage.focused()), ("Words", its_switch.clone()));
    stage.key(Key::Tab);
    stage.frames(3);
    assert!(stage.focused() != its_switch, "{:?}", stage.focused());
}

#[test]
fn a_start_or_a_stop_that_failed_is_said_over_the_icons_and_one_that_went_well_is_not() {
    use astarot_i18n::keys::io_flow as words;
    for language in ["en", "ja"] {
        let _language = astarot_i18n::testing::use_language(language);
        let mut stage = plan_stage(340., 520.);
        for (notice, said, closes) in [
            (words::STOPPED, false, false), (words::APPLIED, false, false), (words::SAVED, false, false),
            (words::STOPPING, true, false), (words::STOP_FAILED, true, true), (words::INVALID_PROJECT, true, true),
        ] {
            stage.projects().notice = Some(notice);
            stage.frames(3);
            assert_eq!(stage.says(&notice.to_string()), said, "{language}: {notice}");
            let close = words::DISMISS_NOTICE.to_string();
            assert_eq!(stage.find(Role::Button, &close).is_some(), closes, "{language}: {notice}");
            if closes {
                stage.click(Role::Button, &close);
                assert_eq!(stage.take_asked(), [PanelAction::DismissNotice]);
            }
        }
    }
}

#[test]
fn every_row_of_a_workflow_is_reached_by_tab_in_narrow_and_scaled_panels() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        for (width, height, scaling) in [(280., 240., 100), (340., 520., 100), (340., 420., 150), (280., 300., 200)] {
            let mut stage = Stage::sized(VoiceState::default(), width, height, scaling);
            stage.app.switches = six();
            stage.app.captions = Some(true);
            stage.app.workflows = Some(workflows());
            let id = stage.save("Speech with a name that is long", WorkflowTemplate::CaptionAndSpeech);
            stage.projects().saved[0].files[0] = 1;
            stage.apply(id);
            stage.workflows().running = stage.projects().active.clone();
            stage.workflows().audience.mic_live = true;
            stage.app.switches[0].on = true;
            stage.frames(3);
            stage.tab_to(Role::Button, &companion::OTHERS.to_string());
            stage.key(Key::Space);
            let mut named: Vec<_> = stage.switches().into_iter().map(|label| (Role::Switch, label)).collect();
            named.extend(stage.icons().into_iter().map(|label| (Role::Button, label)));
            assert_eq!(named.len(), 7, "{language}: {named:?}");
            for (role, label) in named {
                stage.tab_to(role, &label);
                let r = stage.rect(role, &label);
                assert!(r.x >= 0. && r.x + r.w <= width + 0.5 && r.y >= 0. && r.y + r.h <= height + 0.5, "{language} {width}x{height} {scaling}%: {label} {r:?}");
            }
        }
    }
}

#[test]
fn stop_all_is_idle_only_until_work_starts() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = plan_stage(340., 520.);
    let label = astarot_i18n::keys::io_flow::STOP_ALL.to_string();
    assert!(stage.node(Role::Button, &label).is_disabled());
    stage.app.switches[0].pending = true;
    stage.frames(3);
    assert!(!stage.node(Role::Button, &label).is_disabled());
    // Nobody hears it once the core has ended.
    stage.app.ready = false;
    stage.frames(3);
    assert!(stage.node(Role::Button, &label).is_disabled());
}

#[test]
fn pressing_blocked_vrchat_send_replaces_blocked_mic_guidance_without_stacking() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut stage = plan_stage(340., 520.);
    let mic_block = astarot_ui::feature_switches::Block {
        reason: "mic_device".into(),
        action: Some("device".into()),
        missing: Vec::new(),
        budget: None,
    };
    let mic_reason = mic_block.words();
    stage.app.switches.iter_mut().find(|s| s.feature == Feature::MicInput).unwrap().block = Some(mic_block);
    stage.app.explained = Some(Feature::MicInput);
    stage.app.chat = Some(ChatView { on: Err(ChatBlock::Setting), asked: None, refusal: None });
    stage.frames(3);
    let mic_told = told(&name(Feature::MicInput), &mic_reason);
    assert!(stage.says(&mic_told), "mic guidance shown initially");

    // Clicking blocked VRChat send switches the guidance to VRChat send and asks to clear `explained`.
    let chat = chat_name();
    stage.click(Role::Button, &chat);
    assert!(stage.take_asked().contains(&PanelAction::DismissExplained));
    assert!(!stage.says(&mic_told), "previous mic guidance must not stack with VRChat send guidance");
    assert!(stage.says(&chat), "VRChat send guidance shown");
}

#[test]
fn inline_armed_stop_and_quit_replace_buttons_in_place_and_respect_guard() {
    use astarot_ui::panel::{ArmedConfirm, ArmedKind};
    let _language = astarot_i18n::testing::use_language("ja");
    let mut stage = plan_stage(340., 520.);
    stage.app.switches[0].on = true;
    stage.frames(3);
    let stop_label = astarot_i18n::keys::io_flow::STOP_ALL.to_string();
    let confirm_stop = astarot_i18n::keys::io_flow::CONFIRM_STOP_ALL.to_string();
    let quit_label = companion::QUIT.to_string();
    let confirm_quit = astarot_i18n::keys::cpui::safeguard::CONFIRM_QUIT.to_string();
    assert!(stage.find(Role::Button, &stop_label).is_some());
    assert!(stage.find(Role::Button, &quit_label).is_some());

    // Armed Stop all during 400 ms guard: button replaces Stop all in place, click ignored.
    stage.app.armed_confirm = Some(ArmedConfirm {
        kind: ArmedKind::StopAll,
        remaining: 0.95,
        confirmable: false,
        detail: "止まるもの：翻訳".into(),
        focus: true,
    });
    stage.frames(2);
    assert!(stage.find(Role::Button, &stop_label).is_none());
    assert!(stage.find(Role::Button, &confirm_stop).is_some());
    stage.click(Role::Button, &confirm_stop);
    assert!(stage.take_asked().is_empty(), "press inside double-click guard must not confirm");

    // Once past guard: click emits ConfirmStopAll.
    stage.app.armed_confirm.as_mut().unwrap().confirmable = true;
    stage.app.armed_confirm.as_mut().unwrap().remaining = 0.7;
    stage.frames(2);
    stage.click(Role::Button, &confirm_stop);
    assert_eq!(stage.take_asked(), [PanelAction::ConfirmStopAll]);

    // Armed Quit replaces footer Quit in place and confirms once past guard.
    stage.app.armed_confirm = Some(ArmedConfirm {
        kind: ArmedKind::Quit,
        remaining: 0.8,
        confirmable: true,
        detail: "止まるもの：翻訳".into(),
        focus: true,
    });
    stage.frames(2);
    assert!(stage.find(Role::Button, &quit_label).is_none());
    assert!(stage.find(Role::Button, &confirm_quit).is_some());
    stage.click(Role::Button, &confirm_quit);
    assert_eq!(stage.take_asked(), [PanelAction::ConfirmQuit]);

    // Escape consumed by disarming must not close the panel.
    stage.app.armed_confirm = None;
    stage.app.escape_consumed = true;
    stage.key(Key::Escape);
    assert!(!stage.take_asked().contains(&PanelAction::Close));
}

#[test]
fn active_plugin_actions_render_and_trigger_without_hiding_mute_or_stop_all() {
    let _lang = astarot_i18n::testing::use_language("en");
    let mut stage = plan_stage(340.0, 560.0);
    stage.app.plugin_actions = vec![
        astarot_ui::panel::PluginActionInfo {
            generation: 1,
            node_id: "p1".into(),
            plugin_id: "org.example.res".into(),
            plugin_name: "Resident Tools".into(),
            action_id: "reload".into(),
            label: "Reload Glossary".into(),
            description: "Reloads entries".into(),
            vr_menu: true,
        },
    ];
    stage.frames(2);
    let stop_label = astarot_i18n::keys::io_flow::STOP_ALL.to_string();
    assert!(stage.find(Role::Button, &stop_label).is_some(), "Stop all stays pinned");
    stage.click(Role::Button, "Reload Glossary — Reloads entries");
    assert_eq!(
        stage.take_asked(),
        [PanelAction::TriggerPluginAction {
            node_id: "p1".into(),
            action_id: "reload".into(),
        }]
    );
}

#[test]
fn the_message_window_buttons_have_distinct_names_in_both_languages() {
    for language in ["ja", "en"] {
        let _language = astarot_i18n::testing::use_language(language);
        let stage = with_message(SendRules::default());
        let mut labels = std::collections::HashSet::new();
        for (_, node) in stage.nodes().iter().filter(|(_, n)| n.role() == Role::Button) {
            let label = node.label().unwrap_or_default();
            assert!(!label.trim().is_empty());
            assert!(labels.insert(label.to_owned()), "{language} {label}");
        }
        assert!(!labels.is_empty());
    }
}
