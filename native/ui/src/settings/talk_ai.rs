//! Main and settings share Window::MAIN. Only a painted band can take over from the pill.
use super::*;
use crate::core_link::talk_ai::{Mode, Phase, Snapshot};
use astarot_i18n::keys::talk_ai::{self as text_ai, band, screen::source};

const SIZE: (f32, f32) = (420., 116.);
const AVATAR_ERROR_HEIGHT: f32 = 84.;
const PROXY_HEIGHT: f32 = 150.;
const TICK: Duration = Duration::from_millis(250);
const GRACE: Duration = Duration::from_secs(1);

pub(super) fn window() -> Window {
    Window::named("talk_ai_pill")
}

pub(crate) fn visible(s: &Snapshot) -> bool {
    !matches!(s.phase, Phase::Idle | Phase::Failed)
}

fn pill_size(mode: Option<Mode>, factor: f32) -> (f32, f32) {
    // The user can enable the avatar after the non-resizable pill opens.
    let height = if mode == Some(Mode::Proxy) { PROXY_HEIGHT } else { SIZE.1 + AVATAR_ERROR_HEIGHT };
    (SIZE.0 * factor, height * factor)
}

fn position(area: Rect, size: (f32, f32)) -> (f32, f32) {
    (
        area.x + (area.w - size.0 - 12.).max(0.),
        area.y + (area.h - size.1).clamp(0., 12.),
    )
}

pub(crate) fn uses_picker() -> bool {
    use astarot_platform::hotkey_x11::{this_hotkey_session, HotkeySession};
    cfg!(target_os = "linux") && this_hotkey_session() == HotkeySession::WaylandPortal
}

pub(crate) fn source_label(id: &str) -> Option<astarot_i18n::Key> {
    use text_ai::screen_consent as review;
    match id {
        "window" if uses_picker() => Some(review::SELECTED_WINDOW),
        "monitor" if uses_picker() => Some(review::SELECTED_MONITOR),
        "window" => Some(source::WINDOW),
        "monitor" => Some(review::PRIMARY_MONITOR),
        "vr" => Some(source::VR),
        _ => None,
    }
}

pub(crate) fn lines(s: &Snapshot) -> [String; 3] {
    let name = s
        .provider_name
        .as_deref()
        .or(s.provider_id.as_deref())
        .unwrap_or_default();
    let phase = match s.phase {
        Phase::Stopping if s.error.is_some() => band::RETRY,
        Phase::Stopping => band::ENDING,
        Phase::Ready => band::CONNECTED,
        _ => band::STARTING,
    };
    let heading = if s.phase == Phase::Connecting {
        tr!(text_ai::indicator::CONNECTING, name = name).to_string()
    } else {
        format!("{name} · {phase}")
    };
    let sound = if s.sending_audio {
        band::AUDIO_ON
    } else {
        band::AUDIO_OFF
    };
    let output = if s.stream_shared && s.game_shared {
        text_ai::output::LIVE_BOTH
    } else if s.stream_shared {
        text_ai::output::LIVE_STREAM
    } else if s.game_shared {
        text_ai::output::LIVE_GAME
    } else if s.share_output {
        band::OUTPUT_ON
    } else {
        band::OUTPUT_OFF
    };
    let screen = match s.screen_source.as_deref().and_then(source_label) {
        Some(label) if s.sending_screen => tr!(band::SHARING, source = label.to_string()).to_string(),
        Some(label) => tr!(text_ai::screen_consent::PREPARING, source = label.to_string()).to_string(),
        None if s.sending_screen => band::SCREEN_ON.to_string(),
        None => band::SCREEN_OFF.to_string(),
    };
    let screen = if s.mode == Some(Mode::Proxy) && s.phase == Phase::Ready {
        use astarot_i18n::keys::companion::talk_ai::proxy_state as state;
        let status = match s.proxy_state.as_deref() {
            Some("thinking") => state::THINKING,
            Some("answering") => state::ANSWERING,
            Some("yielded") => state::YIELDED,
            Some("muted") => state::MUTED,
            Some("rate_limited") => state::RATE_LIMITED,
            _ => state::LISTENING,
        };
        format!("{} · {status}", band::PROXY_TEXT)
    } else if s.mode == Some(Mode::Proxy) && s.phase == Phase::Stopping && s.proxy_state.is_some() {
        // Keep the last known sharing mode without claiming the worker is still answering.
        band::PROXY_TEXT.to_string()
    } else {
        screen
    };
    [heading, format!("{sound} · {output}"), screen]
}

pub(crate) fn control_error(view: &Snapshot) -> Option<String> {
    let label = match view.control_error.as_deref()? {
        "talk_not_ready" => band::NOT_READY,
        "talk_automatic_turns" => band::AUTOMATIC_TURNS,
        "talk_proxy_disabled" => band::PROXY_OFF,
        _ => band::CONTROL_FAILED,
    };
    Some(label.to_string())
}

fn draw(ui: &mut Ui<'_>, theme: &SegalTheme, s: &Snapshot, avatar_error: Option<astarot_i18n::Key>) -> Option<TalkAction> {
    let proxy = s.mode == Some(Mode::Proxy);
    let stop = if proxy {
        text_ai::proxy::STOP
    } else {
        text_ai::STOP
    };
    let mut pressed = None;
    let [heading, sound, screen] = lines(s);
    ui.column()
        .w_fill()
        .px(10.)
        .py(5.)
        .gap(2.)
        .bg(theme.palette.surface)
        .children(|ui| {
            ui.row()
                .w_fill()
                .flex_wrap()
                .items_center()
                .gap(6.)
                .children(|ui| {
                    if ui.with_theme(danger_theme(&ui.theme(), theme), |ui| {
                        ui.button(stop.to_string())
                            .small()
                            .primary()
                            .disabled(s.phase == Phase::Stopping && s.error.is_none())
                            .clicked()
                    }) {
                        pressed = Some(TalkAction::Stop);
                    }
                    if proxy {
                        for (action, label) in [
                            (TalkAction::Interrupt, text_ai::proxy::STOP_ANSWER),
                            (TalkAction::Resume, text_ai::proxy::RESUME),
                        ] {
                            if s.allows(action) && ui.key(action, |ui| ui.button(label.to_string()).small().clicked()) {
                                pressed = Some(action);
                            }
                        }
                    }
                    segal_cpui::view!(ui, theme, {
                        <text class="text-description">{&heading}</text>
                    });
                });
            ui.text(sound)
                .text_size(theme.typography.description)
                .text_color(if s.share_output || s.stream_shared || s.game_shared {
                    theme.palette.state_warning
                } else {
                    theme.palette.secondary_text
                })
                .w_fill();
            ui.text(screen)
                .text_size(theme.typography.description)
                .w_fill();
            if let Some(reason) = control_error(s) {
                segal_cpui::view!(ui, theme, {
                    <text class="text-description text-state-warning w-full">{reason}</text>
                });
            }
            if !proxy && let Some(error) = avatar_error {
                segal_cpui::view!(ui, theme, {
                    <text class="text-description text-state-warning w-full">{error.to_string()}</text>
                });
            }
        });
    pressed
}

#[derive(Default)]
pub(super) struct Indicator {
    band: Option<Instant>,
    drawn_source: Option<String>,
    last_poll: Option<Instant>,
    drawn: Option<(astarot_platform::TalkTarget, Phase)>,
    pub(super) pill_generation: astarot_platform::TalkTarget,
    pill: Option<Instant>,
    opening: Option<Instant>,
    restoring: Option<Instant>,
    area: Option<Rect>,
    monitor: Option<avatar::Areas>,
    awaiting_band: Option<Instant>,
}

#[derive(Debug, PartialEq)]
enum Action {
    Wait,
    Open,
    Close,
    Restore,
    Stop,
}

impl Indicator {
    pub(super) fn begin_main_frame(&mut self) {
        self.band = None;
    }

    /// Whether a pill open or main-window restore requested by [`Self::decide`] is still awaiting
    /// its first painted frame within [`GRACE`].
    fn awaiting_handover(&self, now: Instant) -> bool {
        let recent = |time: Instant| now.saturating_duration_since(time) < GRACE;
        if let Some(start) = self.restoring {
            return recent(start);
        }
        self.pill.is_none() && self.opening.is_some_and(recent)
    }

    fn decide(
        &mut self,
        now: Instant,
        shown: bool,
        open: bool,
        minimized: bool,
        lost_tray: bool,
    ) -> Action {
        let recent = |time: Instant| now.saturating_duration_since(time) < GRACE;
        // A start wakes update before the first frame. Allow that frame to draw without
        // flashing a second window. A hidden window gets no such delay.
        if shown
            && self.band.is_none()
            && !open
            && self.restoring.is_none()
            && recent(*self.awaiting_band.get_or_insert(now))
        {
            return Action::Wait;
        }
        if shown && self.band.is_some_and(recent) {
            self.awaiting_band = None;
            self.opening = None;
            self.restoring = None;
            self.pill = None;
            return if open { Action::Close } else { Action::Wait };
        }
        if !shown {
            self.band = None;
            self.awaiting_band = None;
        }
        if let Some(start) = self.restoring {
            if !recent(start) && !(open && !minimized && self.pill.is_some_and(recent)) {
                return Action::Stop;
            }
            return Action::Wait;
        }
        if lost_tray || minimized || (!open && self.opening.is_some()) {
            self.restoring = Some(now);
            return Action::Restore;
        }
        if !open {
            self.opening = Some(now);
            return Action::Open;
        }
        if !self.pill.or(self.opening).is_some_and(recent) {
            self.restoring = Some(now);
            return Action::Restore;
        }
        Action::Wait
    }
}

impl SettingsApp {
    pub(super) fn talk_frame(&mut self, ui: &mut Ui<'_>, pill: bool) {
        let Some(link) = &self.core_link else { return };
        let view = link.talk_ai();
        if !visible(&view) {
            return;
        }
        if pill {
            self.talk_indicator.pill_generation = view.generation;
            self.talk_indicator.pill = Some(Instant::now());
        } else {
            self.talk_indicator.band = Some(Instant::now());
            self.talk_indicator.drawn_source.clone_from(&view.screen_source);
            self.talk_indicator.drawn = Some((view.generation, view.phase));
            if let Some(monitor) = ui.window_monitor() {
                self.talk_indicator.area = Some(monitor.work_area);
                self.talk_indicator.monitor = Some(avatar::Areas::new(monitor, ui.monitors()));
            }
        }
        if let Some(action) = ui.key(view.generation, |ui| draw(ui, &self.theme, &view, self.avatar.error)) {
            link.control_talk_ai(action, view.generation);
        }
    }

    /// Called between frames, after pending stops. A pill can keep an existing
    /// conversation visible but cannot authorize a connection or a microphone.
    pub fn sync_talk_band(&mut self, main_visible: bool) {
        self.sync_talk_band_at(main_visible, Instant::now());
    }

    fn sync_talk_band_at(&mut self, main_visible: bool, now: Instant) {
        let Some(link) = &self.core_link else { return };
        let view = link.talk_ai();
        self.avatar.sync(link, &self.config, &view, self.talk_indicator.monitor, self.ended);
        if !visible(&view) || view.phase == Phase::Stopping {
            return;
        }
        let indicator = &self.talk_indicator;
        let recent = |time: Instant| now.saturating_duration_since(time) < GRACE;
        let shown = main_visible && !self.hidden_in_tray && !self.closed_to_tray && !self.main_minimized;
        let current = indicator.drawn.is_some_and(|(generation, _)| generation == view.generation);
        let band = shown && current && indicator.band.is_some_and(recent);
        let pill = indicator.pill_generation == view.generation && indicator.pill.is_some_and(recent);
        let waiting_for_first_frame = shown && !current && view.phase == Phase::Starting;
        let handover = current && indicator.awaiting_handover(now);
        if self.ended || link.talk_start_failed(view.generation) || !(band || pill || waiting_for_first_frame || handover) {
            link.control_talk_ai(TalkAction::Stop, view.generation);
        } else if band && let Some((generation, phase)) = indicator.drawn {
            link.talk_band_shown(generation, phase);
            if phase == Phase::Ready && let Some(source) = &indicator.drawn_source {
                link.screen_band_shown(generation, source.clone());
            }
        }
    }

    fn decide_talk_indicator(
        &mut self,
        now: Instant,
        view: &Snapshot,
        main_visible: bool,
        open: bool,
        unavailable: bool,
    ) -> Action {
        let hidden = self.hidden_in_tray || self.closed_to_tray;
        let shown = main_visible && !hidden && !self.main_minimized;
        let lost_tray = hidden && !self.platform.tray.is_available();
        if unavailable {
            self.talk_indicator.pill = None;
        }
        let current = self.talk_indicator.drawn.is_some_and(|(generation, _)| generation == view.generation);
        // A pill cannot authorize an initial start before the main band has drawn for this generation.
        if view.phase == Phase::Starting && !current && !shown {
            self.talk_indicator.band = None;
            self.talk_indicator.awaiting_band = None;
            return if open { Action::Close } else { Action::Wait };
        }
        self.talk_indicator.decide(
            now,
            shown,
            open,
            open && unavailable,
            lost_tray,
        )
    }

    pub(super) fn update_talk(&mut self, app: &mut AppControl<'_>) -> Option<Duration> {
        let link = self.core_link.clone()?;
        let open = app.windows().contains(&window());
        let view = link.talk_ai();
        if !visible(&view) || self.ended {
            self.talk_indicator = Indicator::default();
            if open {
                app.close_window(window());
            }
            return None;
        }
        // The capture worker changes sending_screen without a status event.
        if view.phase == Phase::Ready && view.screen_source.is_some()
            && self.talk_indicator.last_poll.is_none_or(|time| time.elapsed() >= Duration::from_secs(1))
        {
            self.talk_indicator.last_poll = Some(Instant::now());
            link.refresh_talk_ai();
        }
        let unavailable = !open || !app.is_window_visible(window()) || app.is_window_minimized(window());
        match self.decide_talk_indicator(
            Instant::now(),
            &view,
            app.is_window_visible(Window::MAIN),
            open,
            unavailable,
        ) {
            Action::Open => {
                let mut options = self.main_window_options.clone().unwrap_or_default();
                let factor = (self.theme.ui_scaling_percent as f32 / 100.).max(1.);
                options.size = pill_size(view.mode, factor);
                options.min_size = None;
                options.max_size = None;
                options.title = text_ai::indicator::TITLE.to_string();
                options.always_on_top = true;
                options.decorations = false;
                options.integrated_title_bar = false;
                options.focused = false;
                options.visible = true;
                options.resizable = false;
                options.skip_taskbar = true;
                options.centered = false;
                options.position = self
                    .talk_indicator
                    .area
                    .map(|area| position(area, options.size));
                app.open_window(window(), options);
            }
            Action::Close => app.close_window(window()),
            Action::Restore => self.platform.commands.send(AppCommand::ShowMainWindow),
            Action::Stop => {
                link.control_talk_ai(TalkAction::Stop, view.generation);
            }
            Action::Wait => {}
        }
        Some(if self.avatar.running() { Duration::from_millis(40) } else { TICK })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_core::config::{Environment, Platform as CorePlatform};
    use cpui::{Context, Offscreen, Options, accesskit::Role};

    struct ShownTray;
    impl astarot_platform::TrayService for ShownTray {
        fn is_available(&self) -> bool { true }
        fn set_state(&self, _: astarot_platform::TrayState) {}
        fn set_tooltip(&self, _: &str) {}
        fn set_visible(&self, _: bool) {}
    }

    struct HideableChrome;
    impl astarot_platform::WindowChrome for HideableChrome {
        fn sync(
            &self,
            _: astarot_platform::ChromeMetrics,
            _: &Arc<dyn Fn() + Send + Sync>,
        ) -> astarot_platform::ChromeInput {
            astarot_platform::ChromeInput::default()
        }
        fn hide_window(&self) -> bool { true }
        fn show_window(&self) -> bool { true }
    }

    struct PillHost(SettingsApp);
    impl App for PillHost {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.0.talk_frame(ui, true);
        }
    }

    fn ready_link() -> (tempfile::TempDir, Arc<CoreLink>, Arc<std::sync::Mutex<Vec<String>>>) {
        let dir = tempfile::tempdir().unwrap();
        let env = Environment {
            version: "0.11.0-ui-test".to_string(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let mut options = astarot_core::backend::Options::new(env);
        options.logs = false;
        let endpoints = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = Arc::clone(&endpoints);
        let hooks = crate::core_link::Hooks {
            line: Some(Arc::new(move |line| {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(line)
                    && let Some(endpoint) = value["endpoint"].as_str()
                {
                    seen.lock().unwrap().push(endpoint.to_owned());
                }
            })),
            ui_line: None,
            exit: None,
        };
        let link = CoreLink::start(options, hooks);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !link.is_ready() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(link.is_ready(), "core link ready");
        (dir, link, endpoints)
    }

    fn active_snapshot(mode: Mode) -> Snapshot {
        Snapshot {
            generation: astarot_platform::TalkTarget::allocate().unwrap(),
            phase: Phase::Ready,
            mode: Some(mode),
            session_id: Some(1),
            provider_id: Some("openai".into()),
            provider_name: Some("OpenAI".into()),
            proxy_state: (mode == Mode::Proxy).then(|| "listening".into()),
            sending_audio: mode == Mode::Direct,
            share_output: mode == Mode::Proxy,
            ..Default::default()
        }
    }

    #[test]
    fn closing_to_tray_or_minimizing_keeps_conversation_alive_until_pill_draws() {
        #[derive(Clone, Copy, Debug)]
        enum HideKind {
            HideToTray,
            CloseToTray,
            Minimize,
        }
        for mode in [Mode::Direct, Mode::Proxy] {
            for kind in [HideKind::HideToTray, HideKind::CloseToTray, HideKind::Minimize] {
                let (_dir, link, endpoints) = ready_link();
                let snapshot = active_snapshot(mode);
                let generation = snapshot.generation;
                link.set_talk_ai_for_test(snapshot);

                let mut platform = Platform::noop("0.11.0-ui-test", false);
                platform.tray = Arc::new(ShownTray);
                if matches!(kind, HideKind::HideToTray) {
                    platform.chrome = Arc::new(HideableChrome);
                }
                let config = Arc::clone(link.backend().core().config());
                let mut app = SettingsApp::new(config, platform, FontConfig::default())
                    .with_core_link(Arc::clone(&link))
                    .with_main_window_options(Options::new("ASTAROT"))
                    .with_close_config_on_exit(false)
                    .with_bench_disabled();

                let mut ctx = Context::new(app.theme().to_cpui_theme());
                let mut target = Offscreen::new(900., 700., 1.).unwrap();
                let _ = ctx.frame(&mut target, &mut app);
                app.sync_talk_band(true);
                assert_eq!(link.talk_ai().phase, Phase::Ready, "{mode:?} {kind:?} before hide");

                let main_visible = match kind {
                    HideKind::HideToTray => {
                        assert!(!app.close_requested(Window::MAIN));
                        assert!(app.hidden_in_tray);
                        true
                    }
                    HideKind::CloseToTray => {
                        assert!(app.close_requested(Window::MAIN));
                        assert!(app.closed_to_tray);
                        false
                    }
                    HideKind::Minimize => {
                        app.main_minimized = true;
                        true
                    }
                };

                // Same turn as SettingsApp::update: update_talk requests opening the pill,
                // and sync_talk_band runs before CPUI creates or paints the pill window.
                let t0 = Instant::now();
                let view = link.talk_ai();
                assert_eq!(
                    app.decide_talk_indicator(t0, &view, main_visible, false, true),
                    Action::Open,
                    "{mode:?} {kind:?}"
                );
                app.sync_talk_band_at(main_visible, t0);
                // Another update tick before the pill paints its first frame still waits.
                assert_eq!(
                    app.decide_talk_indicator(t0 + TICK, &view, main_visible, true, false),
                    Action::Wait,
                    "{mode:?} {kind:?} second tick before pill frame"
                );
                app.sync_talk_band_at(main_visible, t0 + TICK);
                assert!(link.backend().dispatcher().wait_idle(Duration::from_secs(5)));
                assert_eq!(
                    link.talk_ai().phase,
                    Phase::Ready,
                    "{mode:?} {kind:?}: stopped before the pill drew its first frame; endpoints={:?}",
                    endpoints.lock().unwrap()
                );
                let stop_endpoint = match mode {
                    Mode::Direct => "/set/disable/talk_ai",
                    Mode::Proxy => "/set/disable/talk_ai_proxy",
                };
                assert!(
                    !endpoints.lock().unwrap().iter().any(|e| e == stop_endpoint),
                    "{mode:?} {kind:?}: issued {stop_endpoint} before pill painted"
                );

                // Once the pill paints its first frame, the conversation stays open past opening GRACE.
                let mut pill_ctx = Context::new(app.theme().to_cpui_theme());
                let mut pill_target = Offscreen::new(420., 150., 1.).unwrap();
                let mut host = PillHost(app);
                let _ = pill_ctx.frame(&mut pill_target, &mut host);
                let mut app = host.0;
                assert!(app.talk_indicator.pill.is_some(), "{mode:?} {kind:?} pill painted");
                assert_eq!(app.talk_indicator.pill_generation, generation);
                let t1 = Instant::now();
                app.sync_talk_band_at(main_visible, t1);
                assert_eq!(link.talk_ai().phase, Phase::Ready, "{mode:?} {kind:?} right after pill frame");
                app.talk_indicator.pill = Some(t1 + GRACE);
                assert_eq!(
                    app.decide_talk_indicator(t1 + GRACE, &view, main_visible, true, false),
                    Action::Wait,
                    "{mode:?} {kind:?} after opening GRACE with live pill"
                );
                app.sync_talk_band_at(main_visible, t1 + GRACE);
                assert_eq!(link.talk_ai().phase, Phase::Ready, "{mode:?} {kind:?} after opening GRACE");

                // Restoring the main window closes the pill once the band paints, and hiding
                // a second time opens the pill again without stopping.
                app.hidden_in_tray = false;
                app.closed_to_tray = false;
                app.main_minimized = false;
                let _ = ctx.frame(&mut target, &mut app);
                let t2 = Instant::now();
                assert_eq!(
                    app.decide_talk_indicator(t2, &view, true, true, false),
                    Action::Close,
                    "{mode:?} {kind:?} close pill after band returns"
                );
                app.sync_talk_band_at(true, t2);
                assert_eq!(link.talk_ai().phase, Phase::Ready, "{mode:?} {kind:?} after restore");

                match kind {
                    HideKind::HideToTray => { assert!(!app.close_requested(Window::MAIN)); }
                    HideKind::CloseToTray => { assert!(app.close_requested(Window::MAIN)); }
                    HideKind::Minimize => { app.main_minimized = true; }
                }
                let t3 = Instant::now();
                assert_eq!(
                    app.decide_talk_indicator(t3, &view, main_visible, false, true),
                    Action::Open,
                    "{mode:?} {kind:?} second hide"
                );
                app.sync_talk_band_at(main_visible, t3);
                assert_eq!(link.talk_ai().phase, Phase::Ready, "{mode:?} {kind:?} second hide");

                // Stopping from the tray menu still ends the conversation.
                app.apply_command(AppCommand::Talk(TalkAction::Stop, generation));
                app.sync_talk_band_at(main_visible, t3);
                assert!(link.backend().dispatcher().wait_idle(Duration::from_secs(5)));
                assert!(
                    endpoints.lock().unwrap().iter().any(|e| e == stop_endpoint),
                    "{mode:?} {kind:?}: tray stop did not send {stop_endpoint}"
                );
                assert_eq!(link.talk_ai().phase, Phase::Idle, "{mode:?} {kind:?} after tray stop");
                assert!(link.shutdown(Duration::from_secs(5)));
            }
        }
    }

    #[test]
    fn handover_restores_main_window_if_pill_fails_and_stops_when_restore_expires() {
        for pill_opened in [false, true] {
            let (_dir, link, endpoints) = ready_link();
            link.set_talk_ai_for_test(active_snapshot(Mode::Proxy));
            let mut platform = Platform::noop("0.11.0-ui-test", false);
            platform.tray = Arc::new(ShownTray);
            platform.chrome = Arc::new(HideableChrome);
            let config = Arc::clone(link.backend().core().config());
            let mut app = SettingsApp::new(config, platform, FontConfig::default())
                .with_core_link(Arc::clone(&link))
                .with_close_config_on_exit(false)
                .with_bench_disabled();

            let mut ctx = Context::new(app.theme().to_cpui_theme());
            let mut target = Offscreen::new(900., 700., 1.).unwrap();
            let _ = ctx.frame(&mut target, &mut app);
            assert!(!app.close_requested(Window::MAIN));

            let view = link.talk_ai();
            let t0 = Instant::now();
            assert_eq!(app.decide_talk_indicator(t0, &view, true, false, true), Action::Open);
            app.sync_talk_band_at(true, t0);
            assert_eq!(link.talk_ai().phase, Phase::Ready);

            // Either the pill failed to open, or it opened and never painted within GRACE.
            let t_restore = if pill_opened { t0 + GRACE } else { t0 + TICK };
            assert_eq!(
                app.decide_talk_indicator(t_restore, &view, true, pill_opened, !pill_opened),
                Action::Restore,
                "pill_opened={pill_opened}"
            );
            // Main window gets GRACE to restore and paint before stopping.
            app.sync_talk_band_at(true, t_restore);
            assert_eq!(link.talk_ai().phase, Phase::Ready, "kept alive while restoring");
            app.sync_talk_band_at(true, t_restore + GRACE - Duration::from_millis(1));
            assert_eq!(link.talk_ai().phase, Phase::Ready, "still within restore grace");

            // Once restore grace expires without a painted band or pill, Stop fires.
            assert_eq!(
                app.decide_talk_indicator(t_restore + GRACE, &view, true, pill_opened, !pill_opened),
                Action::Stop
            );
            app.sync_talk_band_at(true, t_restore + GRACE);
            assert!(link.backend().dispatcher().wait_idle(Duration::from_secs(5)));
            assert_eq!(link.talk_ai().phase, Phase::Idle);
            assert!(endpoints.lock().unwrap().iter().any(|e| e == "/set/disable/talk_ai_proxy"));
            assert!(link.shutdown(Duration::from_secs(5)));
        }

        // If the main window restores and paints its band within GRACE, the conversation recovers
        // and can still be ended from the tray menu while the main window is shown.
        let (_dir, link, endpoints) = ready_link();
        let snapshot = active_snapshot(Mode::Proxy);
        let generation = snapshot.generation;
        link.set_talk_ai_for_test(snapshot);
        let mut platform = Platform::noop("0.11.0-ui-test", false);
        platform.tray = Arc::new(ShownTray);
        platform.chrome = Arc::new(HideableChrome);
        let config = Arc::clone(link.backend().core().config());
        let mut app = SettingsApp::new(config, platform, FontConfig::default())
            .with_core_link(Arc::clone(&link))
            .with_close_config_on_exit(false)
            .with_bench_disabled();

        let mut ctx = Context::new(app.theme().to_cpui_theme());
        let mut target = Offscreen::new(900., 700., 1.).unwrap();
        let _ = ctx.frame(&mut target, &mut app);
        assert!(!app.close_requested(Window::MAIN));

        let view = link.talk_ai();
        let t0 = Instant::now();
        assert_eq!(app.decide_talk_indicator(t0, &view, true, false, true), Action::Open);
        assert_eq!(app.decide_talk_indicator(t0 + TICK, &view, true, false, true), Action::Restore);
        app.sync_talk_band_at(true, t0 + TICK);
        assert_eq!(link.talk_ai().phase, Phase::Ready);

        // Main window comes back and paints before restore grace expires.
        app.apply_command(AppCommand::ShowMainWindow);
        let _ = ctx.frame(&mut target, &mut app);
        let t_back = Instant::now();
        assert_eq!(app.decide_talk_indicator(t_back, &view, true, false, true), Action::Wait);
        assert!(app.talk_indicator.restoring.is_none());
        assert!(app.talk_indicator.opening.is_none());
        app.sync_talk_band_at(true, t_back);
        assert_eq!(link.talk_ai().phase, Phase::Ready);

        // Tray menu "End proxy conversation" while main window is visible still ends it.
        app.apply_command(AppCommand::Talk(TalkAction::Stop, generation));
        app.sync_talk_band_at(true, t_back);
        assert!(link.backend().dispatcher().wait_idle(Duration::from_secs(5)));
        assert_eq!(link.talk_ai().phase, Phase::Idle);
        assert!(endpoints.lock().unwrap().iter().any(|e| e == "/set/disable/talk_ai_proxy"));
        assert!(link.shutdown(Duration::from_secs(5)));
    }

    #[test]
    fn handover_does_not_authorize_unindicated_start_or_audio_or_override_exit() {
        let (_dir, link, endpoints) = ready_link();
        let mut platform = Platform::noop("0.11.0-ui-test", false);
        platform.tray = Arc::new(ShownTray);
        platform.chrome = Arc::new(HideableChrome);
        let config = Arc::clone(link.backend().core().config());
        let mut app = SettingsApp::new(config, platform, FontConfig::default())
            .with_core_link(Arc::clone(&link))
            .with_close_config_on_exit(false)
            .with_bench_disabled();

        // 1. An unindicated Phase::Starting hidden before first frame must not open a pill and must cancel.
        assert!(link.start_talk_ai(crate::core_link::talk_ai::Consent::Audio {
            provider: "openai",
            destination: "https://api.openai.com/v1",
        }));
        app.main_minimized = true;
        let t0 = Instant::now();
        let view = link.talk_ai();
        assert_eq!(app.decide_talk_indicator(t0, &view, true, false, true), Action::Wait);
        assert!(app.talk_indicator.opening.is_none());
        app.sync_talk_band_at(true, t0);
        assert_eq!(link.talk_ai().phase, Phase::Idle, "unindicated start cancelled");

        // 2. Handover or pill must not authorize /set/enable/talk_ai_audio when Ready without audio_started.
        app.main_minimized = false;
        let mut ready = active_snapshot(Mode::Direct);
        ready.sending_audio = false;
        let generation = ready.generation;
        link.set_talk_ai_for_test(ready);
        app.talk_indicator.drawn = Some((generation, Phase::Connecting));
        app.talk_indicator.band = Some(t0);
        app.main_minimized = true;
        let view = link.talk_ai();
        assert_eq!(app.decide_talk_indicator(t0, &view, true, false, true), Action::Open);
        app.sync_talk_band_at(true, t0);
        assert!(link.backend().dispatcher().wait_idle(Duration::from_secs(5)));
        assert_eq!(link.talk_ai().phase, Phase::Ready);
        assert!(
            !endpoints.lock().unwrap().iter().any(|e| e == "/set/enable/talk_ai_audio"),
            "handover must not authorize microphone audio"
        );

        // 3. Ending the app stops immediately even while awaiting handover.
        app.ended = true;
        app.sync_talk_band_at(true, t0);
        assert!(link.backend().dispatcher().wait_idle(Duration::from_secs(5)));
        assert_eq!(link.talk_ai().phase, Phase::Idle);
        assert!(endpoints.lock().unwrap().iter().any(|e| e == "/set/disable/talk_ai"));
        assert!(link.shutdown(Duration::from_secs(5)));
    }

    #[test]
    fn awaiting_handover_respects_state_and_grace_boundaries() {
        let t0 = Instant::now();
        let mut indicator = Indicator::default();
        assert!(!indicator.awaiting_handover(t0));

        // Opening pill without a painted pill frame holds for < GRACE only.
        indicator.opening = Some(t0);
        assert!(indicator.awaiting_handover(t0));
        assert!(indicator.awaiting_handover(t0 + GRACE - Duration::from_millis(1)));
        assert!(!indicator.awaiting_handover(t0 + GRACE));

        // Once the pill has painted, opening handover ends immediately.
        indicator.pill = Some(t0);
        assert!(!indicator.awaiting_handover(t0));

        // Restoring the main window holds for < GRACE from restoring start.
        indicator.restoring = Some(t0 + TICK);
        assert!(indicator.awaiting_handover(t0 + TICK));
        assert!(indicator.awaiting_handover(t0 + TICK + GRACE - Duration::from_millis(1)));
        assert!(!indicator.awaiting_handover(t0 + TICK + GRACE));
    }

    #[test]
    fn minimize_and_restore_waits_for_the_band_to_paint() {
        let now = Instant::now();
        let mut state = Indicator::default();
        assert_eq!(state.decide(now, true, false, false, false), Action::Wait);
        state.band = Some(now);
        assert_eq!(state.decide(now, true, false, false, false), Action::Wait);
        assert_eq!(state.decide(now, false, false, false, false), Action::Open);
        state.pill = Some(now);
        assert_eq!(state.decide(now, false, true, false, false), Action::Wait);
        assert_eq!(state.decide(now, true, true, false, false), Action::Wait);
        state.band = Some(now);
        assert_eq!(state.decide(now, true, true, false, false), Action::Close);
    }

    #[test]
    fn loss_of_tray_recovers_the_window_and_keeps_a_working_pill_until_then() {
        let now = Instant::now();
        let mut state = Indicator::default();
        assert_eq!(state.decide(now, false, true, false, true), Action::Restore);
        state.pill = Some(now + GRACE);
        assert_eq!(
            state.decide(now + GRACE, false, true, false, true),
            Action::Wait
        );
        state.band = Some(now + GRACE);
        assert_eq!(
            state.decide(now + GRACE, true, true, false, false),
            Action::Close
        );
    }

    #[test]
    fn missing_minimized_or_unpainted_pill_restores_then_stops_if_no_band_returns() {
        let now = Instant::now();
        for (open, minimized) in [(false, false), (true, true), (true, false)] {
            let mut state = Indicator::default();
            assert_eq!(state.decide(now, false, false, false, false), Action::Open);
            let later = now + GRACE;
            assert_eq!(
                state.decide(later, false, open, minimized, false),
                Action::Restore
            );
            assert_eq!(
                state.decide(later + TICK, true, open, minimized, false),
                Action::Wait
            );
            assert_eq!(
                state.decide(later + GRACE, true, open, minimized, false),
                Action::Stop
            );
        }
    }

    #[test]
    fn stale_band_needs_a_pill_even_when_the_desktop_does_not_report_minimization() {
        let now = Instant::now();
        let mut state = Indicator {
            band: Some(now),
            ..Default::default()
        };
        assert_eq!(
            state.decide(now + GRACE, true, false, false, false),
            Action::Open
        );
    }

    #[test]
    fn pill_fits_the_work_area_even_left_of_the_primary_screen() {
        let area = Rect {
            x: -1280.,
            y: 24.,
            w: 1280.,
            h: 900.,
        };
        assert_eq!(position(area, SIZE), (-432., 36.));
        assert_eq!(position(area, (1400., 900.)), (-1280., 24.));
    }

    #[test]
    fn sending_flags_are_independent_of_connection_and_the_source_is_localized() {
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            let mut view = Snapshot::default();
            assert!(!visible(&view));
            view.phase = Phase::Connecting;
            view.provider_name = Some("Gemini Live".into());
            assert!(visible(&view));
            let [heading, sound, screen] = lines(&view);
            assert!(heading.contains("Gemini Live"));
            assert!(sound.contains(&band::AUDIO_OFF.to_string()));
            assert!(sound.contains(&band::OUTPUT_OFF.to_string()));
            assert_eq!(screen, band::SCREEN_OFF.to_string());
            view.phase = Phase::Ready;
            for id in ["monitor", "window", "vr"] {
                let label = source_label(id).unwrap();
                view.sending_screen = false;
                view.screen_source = Some(id.into());
                assert!(lines(&view)[2].contains(&label.to_string()));
                let pending = lines(&view);
                view.sending_screen = true;
                assert_ne!(lines(&view), pending);
                assert!(lines(&view)[2].contains(&label.to_string()));
            }
            view.phase = Phase::Stopping;
            assert!(visible(&view));
            view.phase = Phase::Failed;
            assert!(!visible(&view));
        }
    }

    struct Host {
        theme: SegalTheme,
        view: Snapshot,
        pressed: Option<TalkAction>,
        error: Option<astarot_i18n::Key>,
    }
    impl App for Host {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.pressed = draw(ui, &self.theme, &self.view, self.error).or(self.pressed);
        }
    }

    #[test]
    fn the_band_and_pill_warn_only_for_the_purposes_using_a_virtual_mic() {
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            for (game_shared, stream_shared, expected) in [
                (false, false, band::OUTPUT_OFF),
                (true, false, text_ai::output::LIVE_GAME),
                (false, true, text_ai::output::LIVE_STREAM),
                (true, true, text_ai::output::LIVE_BOTH),
            ] {
                let view = Snapshot { game_shared, stream_shared, ..Default::default() };
                assert!(lines(&view)[1].contains(&expected.to_string()));
            }
        }
    }

    #[test]
    fn stopping_keeps_the_last_known_media_and_offers_a_retry_after_refusal() {
        let _language = astarot_i18n::testing::use_language("ja");
        let mut view = Snapshot {
            phase: Phase::Stopping,
            provider_name: Some("OpenAI".into()),
            sending_audio: true,
            share_output: true,
            ..Default::default()
        };
        let [heading, sound, _] = lines(&view);
        assert!(heading.contains(&band::ENDING.to_string()));
        assert!(sound.contains(&band::AUDIO_ON.to_string()));
        assert!(sound.contains(&band::OUTPUT_ON.to_string()));
        view.error = Some("talk_request_failed".into());
        assert!(lines(&view)[0].contains(&band::RETRY.to_string()));
    }

    #[test]
    fn pill_shows_a_model_failure_while_the_main_window_is_hidden() {
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            let theme = SegalTheme::lilac();
            let mut ctx = Context::new(theme.to_cpui_theme());
            let (width, height) = pill_size(Some(Mode::Direct), 1.);
            let mut target = Offscreen::new(width, height, 1.).unwrap();
            let error = text_ai::avatar::problem::AVATAR_MODEL_IMAGES_TOO_LARGE;
            let mut host = Host {
                theme,
                view: Snapshot {phase: Phase::Ready, mode: Some(Mode::Direct), ..Default::default()},
                error: None,
                pressed: None,
            };
            for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
            host.error = Some(error);
            for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
            let label = error.to_string();
            assert!(ctx.accessibility().nodes.iter().any(|(_, n)|
                (n.label() == Some(&label) || n.value() == Some(&label))
                && n.bounds().is_some_and(|r| r.y1 <= f64::from(height) && r.x1 <= f64::from(width + 1.))));
        }
    }

    #[test]
    fn proxy_buttons_follow_the_live_state_and_accept_keyboard_activation() {
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            for (state, expected) in [
                ("thinking", Some(TalkAction::Interrupt)),
                ("answering", Some(TalkAction::Interrupt)),
                ("yielded", Some(TalkAction::Resume)),
                ("rate_limited", Some(TalkAction::Resume)),
                ("muted", None),
                ("listening", None),
            ] {
                let theme = SegalTheme::lilac();
                let mut ctx = Context::new(theme.to_cpui_theme());
                ctx.set_window_focused(true);
                let (width, height) = pill_size(Some(Mode::Proxy), 1.);
                assert_eq!(height, PROXY_HEIGHT);
                let mut target = Offscreen::new(width, height, 1.).unwrap();
                let mut host = Host {
                    theme,
                    view: Snapshot {
                        phase: Phase::Ready, mode: Some(Mode::Proxy), session_id: Some(1),
                        proxy_state: Some(state.into()), ..Default::default()
                    },
                    pressed: None,
                    error: None,
                };
                for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
                let nodes = ctx.accessibility().nodes;
                let buttons = nodes.iter().filter(|(_, n)| n.role() == Role::Button).count();
                assert_eq!(buttons, 1 + usize::from(expected.is_some()));
                if expected.is_some() {
                    for key in [cpui::Key::Tab, cpui::Key::Tab, cpui::Key::Enter] {
                        ctx.input.keys.push(key);
                        let _ = ctx.frame(&mut target, &mut host);
                    }
                    assert_eq!(host.pressed, expected, "{language} {state}");
                }
            }
        }
    }

    #[test]
    fn narrow_band_and_pill_expose_status_and_end_by_keyboard() {
        for language in ["en", "ja"] {
            let _language = astarot_i18n::testing::use_language(language);
            for (mode, stop) in [
                (Mode::Direct, text_ai::STOP),
                (Mode::Proxy, text_ai::proxy::STOP),
            ] {
                let height = if mode == Mode::Proxy { PROXY_HEIGHT } else { SIZE.1 };
                for (width, height, scale) in
                    [(SIZE.0, height, 100), (320., 160., 100), (840., height * 2., 200)]
                {
                    let theme = SegalTheme::lilac().with_ui_scaling(scale);
                    let mut ctx = Context::new(theme.to_cpui_theme());
                    ctx.set_window_focused(true);
                    let mut target = Offscreen::new(width, height, 1.).unwrap();
                    let mut host = Host {
                        theme,
                        view: Snapshot {
                            phase: Phase::Ready,
                            mode: Some(mode),
                            session_id: Some(1),
                            proxy_state: Some("answering".into()),
                            provider_name: Some("OpenAI Realtime".into()),
                            control_error: Some("talk_automatic_turns".into()),
                            sending_audio: mode == Mode::Direct,
                            share_output: true,
                            sending_screen: mode == Mode::Direct,
                            screen_source: Some("window".into()),
                            ..Default::default()
                        },
                        pressed: None,
                        error: None,
                    };
                    for _ in 0..3 {
                        let _ = ctx.frame(&mut target, &mut host);
                    }
                    let nodes = ctx.accessibility().nodes;
                    let button = nodes
                        .iter()
                        .find(|(_, n)| {
                            n.role() == Role::Button && n.label() == Some(&stop.to_string())
                        })
                        .unwrap();
                    assert!(button.1.bounds().unwrap().x1 <= width as f64);
                    for line in lines(&host.view).into_iter().chain([band::AUTOMATIC_TURNS.to_string()]) {
                        assert!(
                            nodes.iter().any(|(_, n)| (n.label() == Some(&line)
                                || n.value() == Some(&line))
                                && n.bounds().is_some_and(
                                    |r| r.x1 <= width as f64 + 1. && r.y1 <= height as f64 + 1.
                                )),
                            "{language}: {line}"
                        );
                    }
                    assert_eq!(host.pressed, None);
                    for key in [cpui::Key::Tab, cpui::Key::Enter] {
                        ctx.input.keys.push(key);
                        let _ = ctx.frame(&mut target, &mut host);
                    }
                    assert_eq!(host.pressed, Some(TalkAction::Stop), "{language} {mode:?}");
                }
            }
        }
    }
}
