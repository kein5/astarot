//! Inline two-step confirmation for Stop all and Quit (decided on 2026-12-25):
//! the first press swaps the Stop all / Quit button in place into a danger confirmation button
//! with a 5-second visual countdown bar and a 0.4-second double-click guard; a second press
//! within the window executes the action, and Escape (on desktop) or timeout restores the
//! original button without opening a modal dialog.
//!
//! VR shares [`armed_progress`] and [`what_stops`] from here for the wrist launcher's Stop all
//! button and running workflow rows on the VR panel.
use super::*;
use astarot_core::controller::Core;
use astarot_i18n::keys::cpui::safeguard;
use astarot_i18n::keys::{io_flow as words, node_graph::sidebar};

/// How long an armed inline Stop all / Quit confirmation button stays active before reverting.
pub const CONFIRM_WINDOW: Duration = Duration::from_secs(5);

/// Brief guard after arming so an accidental double-click cannot confirm immediately.
pub const CONFIRM_GUARD: Duration = Duration::from_millis(400);

/// Repaint interval while the button's visual countdown indicator is animating.
const COUNTDOWN_TICK: Duration = Duration::from_millis(33);
const COUNTDOWN_TICK_REDUCED: Duration = Duration::from_millis(250);

/// Countdown snapshot for an armed inline confirmation button.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ArmedProgress {
    /// Fraction of [`CONFIRM_WINDOW`] remaining (`1.0` just armed -> `0.0` expired).
    pub remaining: f32,
    /// True once [`CONFIRM_GUARD`] has elapsed and a second press is accepted.
    pub confirmable: bool,
    /// Delay until the next repaint for the shrinking bar or guard/window boundary.
    pub next_repaint: Duration,
}

/// Computes the remaining fraction, double-click guard state, and next repaint delay for an
/// inline confirmation armed at `armed_at`. Returns `None` once [`CONFIRM_WINDOW`] has elapsed.
pub(crate) fn armed_progress(now: Instant, armed_at: Instant, reduced_motion: bool) -> Option<ArmedProgress> {
    let elapsed = now.saturating_duration_since(armed_at);
    if elapsed >= CONFIRM_WINDOW {
        return None;
    }
    let remaining = (1.0 - elapsed.as_secs_f32() / CONFIRM_WINDOW.as_secs_f32()).clamp(0.0, 1.0);
    let confirmable = elapsed >= CONFIRM_GUARD;
    let left = CONFIRM_WINDOW.saturating_sub(elapsed);
    let until_guard = CONFIRM_GUARD.saturating_sub(elapsed);
    let tick = if reduced_motion { COUNTDOWN_TICK_REDUCED } else { COUNTDOWN_TICK };
    let next = if confirmable { tick.min(left) } else { tick.min(until_guard).min(left) };
    Some(ArmedProgress { remaining, confirmable, next_repaint: next.max(Duration::from_millis(1)) })
}

/// The window that holds the armed inline confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AskedIn {
    Main,
    Panel,
}

/// Which destructive action is armed on a desktop button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArmedKind {
    StopAll,
    Quit,
}

/// Snapshot passed to a desktop view while an inline Stop all / Quit confirmation is armed.
#[derive(Debug, Clone, PartialEq)]
pub struct ArmedConfirm {
    pub kind: ArmedKind,
    /// Fraction of [`CONFIRM_WINDOW`] remaining (`1.0` just armed -> `0.0` expired).
    pub remaining: f32,
    /// True once [`CONFIRM_GUARD`] has elapsed and a second press is accepted.
    pub confirmable: bool,
    /// Tooltip / accessible description telling what will stop and how to confirm or cancel.
    pub detail: String,
    /// Focus the inline confirm button on this frame (set once when armed).
    pub focus: bool,
}

#[derive(Debug)]
pub(super) struct StopQuestion {
    place: AskedIn,
    /// It is about quitting, which ends the app too.
    quits: bool,
    /// Frame clock timestamp when the button entered the armed state; `None` until the first frame
    /// draws it (for out-of-band commands like hotkeys or tray clicks).
    armed_at: Option<Instant>,
    /// Kept from the last look: the downloads cannot be read while they change.
    downloading: bool,
    /// Move keyboard focus to the inline confirmation button on the first frame it is drawn.
    focus_on_arm: bool,
}

/// What a stop would end now.
#[derive(Debug, Default)]
struct Running {
    switches: [bool; 6],
    talk: bool,
    chat: bool,
    phrase: bool,
    downloads: bool,
    servers: bool,
    files: bool,
}

impl Running {
    fn read(core: &Core, downloads: bool) -> Self {
        Self {
            switches: core.active_features(),
            talk: core.talk_ai_active(),
            chat: core.manual_chat_active(),
            phrase: core.recording_phrase(),
            downloads,
            servers: !core.speech_servers().owned_idle(),
            files: core.saving_files(),
        }
    }

    /// What stops, by name. Nothing where nothing runs.
    fn names(&self) -> Vec<String> {
        let switches = Feature::ALL.into_iter().zip(self.switches).map(|(feature, on)| (on, feature.label()));
        let rest = [
            (self.talk, config_page::side_menu_labels::TALK_AI),
            (self.chat, words::STOP_CHAT),
            (self.phrase, words::STOP_PHRASE),
            (self.downloads, sidebar::DOWNLOADS),
            (self.servers, sidebar::SERVERS),
            (self.files, words::STOP_FILES),
        ];
        switches.chain(rest).filter(|(on, _)| *on).map(|(_, name)| name.to_string()).collect()
    }

    fn list(&self) -> Option<String> {
        let names = self.names();
        if names.is_empty() {
            return None;
        }
        let list = tr!(words::STOP_LIST, list = names.join(&words::LIST_SEPARATOR.to_string()));
        Some(if self.files { format!("{list}\n{}", words::STOP_FILES_END) } else { list.to_string() })
    }

    fn words(&self) -> String {
        self.list().unwrap_or_else(|| words::STOP_NOTHING.to_string())
    }
}

/// What a stop would end now, for the question before it. `downloads` is whether a download is on
/// its way.
pub(crate) fn what_stops(core: &Core, downloads: bool) -> String {
    Running::read(core, downloads).words()
}

pub(super) fn running_now(core: &Core, downloads: bool) -> String {
    use astarot_i18n::keys::message_outputs as labels;
    let names = Running::read(core, downloads).names();
    if names.is_empty() { labels::STOPPED.to_string() } else { format!("{} · {}", labels::RUNNING, names.join(" · ")) }
}

impl SettingsApp {
    // Sidebar dialogs hide the main bar. Dismiss them before the countdown and
    // let the normal dialog close path release focus to the confirmation.
    fn reveal_main_confirmation(&mut self, place: AskedIn) {
        if place == AskedIn::Main && self.sidebar_dialog.take() == Some(super::SidebarDialog::Settings) {
            self.graph_workspace = true;
        }
    }

    /// Arms inline confirmation in `place` for stopping everything. Returns false where there is
    /// nothing to stop: no core, or a stop that is already on its way.
    pub(super) fn ask_stop(&mut self, place: AskedIn) -> bool {
        if self.realtime.is_none() || self.io_flow.stopping_all() {
            return false;
        }
        self.reveal_main_confirmation(place);
        if place == AskedIn::Main {
            // One confirmation at a time. Unsaved edits stay as they are.
            self.node_graph.keep_editing();
        }
        self.stop_question = Some(StopQuestion { place, quits: false, armed_at: None, downloading: false, focus_on_arm: true });
        true
    }

    /// Arms inline confirmation in `place` for quitting, and brings that window to the front.
    /// Unsaved edits have a question of their own, which leads back to them too: it stands alone
    /// while nothing would be cut short, and follows this one otherwise.
    pub(super) fn ask_to_quit(&mut self, place: AskedIn) -> CommandEffect {
        self.reveal_main_confirmation(place);
        if self.node_graph.has_unsaved_changes() && !self.work_in_progress() {
            self.may_leave_workflow(NodeGraphAction::Quit);
            return self.apply_command(AppCommand::ShowMainWindow);
        }
        if place == AskedIn::Main {
            self.node_graph.keep_editing();
        }
        self.stop_question = Some(StopQuestion { place, quits: true, armed_at: None, downloading: false, focus_on_arm: true });
        match place {
            AskedIn::Main => self.apply_command(AppCommand::ShowMainWindow),
            AskedIn::Panel => CommandEffect::OpenControlPanel,
        }
    }

    /// An unconfirmed request to quit. A confirmation already armed in the control panel stays there.
    pub(super) fn ask_to_quit_from_outside(&mut self) -> CommandEffect {
        self.ask_to_quit(self.stop_question.as_ref().map_or(AskedIn::Main, |asked| asked.place))
    }

    /// The press of the hotkey or in the tray menu, from whatever program has the keyboard: the
    /// window that holds the inline confirmation comes to the front. A confirmation already armed
    /// in the control panel stays there.
    pub(super) fn ask_stop_from_outside(&mut self) -> CommandEffect {
        let place = self.stop_question.as_ref().map_or(AskedIn::Main, |asked| asked.place);
        match place {
            _ if !self.ask_stop(place) => CommandEffect::None,
            AskedIn::Main => self.apply_command(AppCommand::ShowMainWindow),
            AskedIn::Panel => CommandEffect::OpenControlPanel,
        }
    }

    /// Takes the armed confirmation back when the window that holds it closes.
    pub(super) fn drop_stop_question(&mut self, place: AskedIn) {
        self.stop_question.take_if(|asked| asked.place == place);
    }

    /// Advances the inline 5-second confirmation timer for `place` and returns the armed state
    /// to render on the Stop all / Quit button, plus whether Escape was consumed to disarm it.
    pub(super) fn prepare_armed_confirm(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, place: AskedIn) -> (Option<ArmedConfirm>, bool) {
        let mut asked = self.stop_question.take_if(|asked| asked.place == place)
            .filter(|asked| asked.quits || (self.realtime.is_some() && !self.io_flow.stopping_all()));
        let Some(asked) = &mut asked else {
            return (None, false);
        };
        if ui.take_key(cpui::Key::Escape) {
            ui.request_repaint();
            return (None, true);
        }
        let now = ui.input().time.unwrap_or_else(Instant::now);
        let armed_at = *asked.armed_at.get_or_insert(now);
        let continuous = theme.motion.continuous_enabled(ui);
        let Some(progress) = armed_progress(now, armed_at, !continuous) else {
            ui.request_repaint();
            return (None, false);
        };
        if continuous {
            ui.request_repaint();
        } else {
            ui.request_repaint_after(progress.next_repaint);
        }

        let core = self.realtime.as_ref().map(|controller| Arc::clone(controller.backend().core()));
        if let Some(idle) = core.as_ref().and_then(|core| core.workflow_downloads_idle()) {
            asked.downloading = !idle;
        }
        let scope = if asked.quits {
            self.what_a_quit_ends(core.as_deref())
        } else {
            core.map(|core| what_stops(&core, asked.downloading))
        };
        let hint = words::CONFIRM_HINT.to_string();
        let detail = match scope {
            Some(scope) => format!("{scope}\n{hint}"),
            None => hint,
        };
        let kind = if asked.quits { ArmedKind::Quit } else { ArmedKind::StopAll };
        let focus = std::mem::take(&mut asked.focus_on_arm);
        self.stop_question = Some(StopQuestion { ..*asked });
        (Some(ArmedConfirm { kind, remaining: progress.remaining, confirmable: progress.confirmable, detail, focus }), false)
    }

    /// Whether the currently armed inline confirmation has passed [`CONFIRM_GUARD`].
    fn armed_past_guard(&self, ui: &Ui<'_>, quits: bool) -> bool {
        let Some(asked) = &self.stop_question else { return false };
        if asked.quits != quits {
            return false;
        }
        let now = ui.input().time.unwrap_or_else(Instant::now);
        asked.armed_at.is_some_and(|at| now.saturating_duration_since(at) >= CONFIRM_GUARD)
    }

    /// Executes Stop all after the user confirms the armed inline button.
    pub(super) fn execute_armed_stop(&mut self, ui: &mut Ui<'_>) {
        if !self.armed_past_guard(ui, false) {
            return;
        }
        self.stop_question = None;
        if self.realtime.is_none() || self.io_flow.stopping_all() {
            return;
        }
        self.stop_from_desktop();
        // Start background polling even if this was the window's last frame.
        ui.waker().wake();
        ui.request_repaint();
    }

    /// Executes Quit after the user confirms the armed inline button.
    pub(super) fn execute_armed_quit(&mut self, ui: &mut Ui<'_>) {
        if !self.armed_past_guard(ui, true) {
            return;
        }
        self.stop_question = None;
        if self.may_leave_workflow(NodeGraphAction::Quit) {
            self.ending = Some(Ending::Quit);
        } else {
            // The question about unsaved workflow edits is in the main window.
            self.platform.commands.send(AppCommand::ShowMainWindow);
        }
        ui.request_repaint();
    }

    /// What quitting would cut short, for the tooltip before it. Nothing where nothing would be.
    fn what_a_quit_ends(&mut self, core: Option<&Core>) -> Option<String> {
        let downloading = self.downloading();
        let running = core.and_then(|core| Running::read(core, downloading).list());
        let unsaved = self.settings_unsaved().then(|| safeguard::QUIT_UNSAVED.to_string());
        let lines: Vec<_> = running.into_iter().chain(unsaved).collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{Context, FontSet, Key, Offscreen, accesskit::Role};

    const TEST_DIALOG: &str = "stop-all";

    const EVERYTHING: Running =
        Running { switches: [true; 6], talk: true, chat: true, phrase: true, downloads: true, servers: true, files: true };

    #[test]
    fn the_question_names_what_stops_and_only_that() {
        for (language, everything, talk, nothing) in [
            (
                "ja",
                "止まるもの：翻訳、マイク入力、聞き取り、チャット読み取り（OCR）、テキスト読み上げ（TTS）、\
                 ボイスチェンジャー（RVC）、おしゃべりAI、手入力のチャットの処理、定型文の録音、ダウンロード、音声サーバー、\
                 ファイルへの保存\nファイルへの保存はここで終わります。次の保存は新しいファイルになります。",
                "止まるもの：おしゃべりAI",
                "動作中の機能はありません。外部サーバーとの接続が残っていれば切ります。",
            ),
            (
                "en",
                "This stops: Translation, Mic input, Listening, Chat reading (OCR), Text to speech (TTS), Voice changer (RVC), \
                 Talk AI, Manual chat in progress, Saved phrase recording, Downloads, Speech servers, Saving to files\n\
                 Saving to files ends here. The next save starts new files.",
                "This stops: Talk AI",
                "Nothing is running. Any connection left to an external server will be closed.",
            ),
        ] {
            let _language = astarot_i18n::testing::use_language(language);
            assert_eq!(EVERYTHING.words(), everything);
            assert_eq!(Running { talk: true, ..Running::default() }.words(), talk);
            assert_eq!(Running::default().words(), nothing);
        }
    }

    /// Talking to others while the talk is saved: what a stop by mistake would end.
    const TALKING: Running = Running {
        switches: [true, true, false, false, true, false],
        servers: true,
        files: true,
        talk: false,
        chat: false,
        phrase: false,
        downloads: false,
    };

    struct Question {
        theme: SegalTheme,
        detail: String,
        ask: bool,
        confirmed: usize,
    }

    impl App for Question {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if std::mem::take(&mut self.ask) {
                ui.open_dialog(TEST_DIALOG);
            }
            let (question, confirm) = (words::STOP_QUESTION.to_string(), words::STOP_ALL.to_string());
            self.confirmed += usize::from(crate::confirm::ask(ui, &self.theme, TEST_DIALOG, &question, Some(&self.detail), &confirm));
        }
    }

    /// Both answers are seen at once in the windows people use. In the smallest ones the words
    /// scroll, and the keyboard brings each answer into view.
    #[test]
    fn both_answers_stay_in_reach_in_small_windows_and_at_double_scale() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
        let fonts: FontSet =
            FontConfig { strategy: FontStrategy::discover_bundled_in(&[root]), ..Default::default() }.to_cpui_font_set();
        let whole = [(1280., 720., 100), (640., 480., 100), (320., 400., 100), (400., 300., 100), (1280., 720., 200)];
        let tight = [(400., 200., 100), (280., 240., 100), (640., 480., 200)];
        for (language, (running, sizes, at_once)) in ["ja", "en"].into_iter().flat_map(|language| {
            [(TALKING, &whole[..], true), (TALKING, &tight[..], false), (EVERYTHING, &whole[..2], true), (EVERYTHING, &tight[..], false)]
                .map(|case| (language, case))
        }) {
            let _language = astarot_i18n::testing::use_language(language);
            for &(w, h, scale) in sizes {
                let theme = SegalTheme::lilac().with_ui_scaling(scale).with_reduced_motion(true);
                let mut ctx = Context::new(theme.to_cpui_theme());
                ctx.set_window_focused(true);
                let mut target = Offscreen::with_fonts(w, h, 1., &fonts).unwrap();
                let mut question = Question { theme, detail: running.words(), ask: true, confirmed: 0 };
                let mut draw = |ctx: &mut Context, question: &mut Question, key: Option<Key>| {
                    if let Some(key) = key {
                        ctx.input.push_key(key);
                    }
                    for _ in 0..3 {
                        let _ = ctx.frame(&mut target, question);
                    }
                };
                let inside = |b: cpui::accesskit::Rect| b.x0 >= 0. && b.y0 >= 0. && b.x1 <= f64::from(w) && b.y1 <= f64::from(h);
                let case = format!("{language} {w}x{h} {scale}%: {}", question.detail);
                draw(&mut ctx, &mut question, None);
                if at_once {
                    let nodes = ctx.accessibility().nodes;
                    let answers: Vec<_> = nodes.iter().filter(|(_, n)| n.role() == Role::Button).filter_map(|(_, n)| n.bounds()).collect();
                    assert_eq!(answers.len(), 2, "{case}");
                    assert!(answers.iter().all(|&b| inside(b)), "{case} {answers:?}");
                }
                for (key, name) in [
                    (Key::Tab, words::STOP_ALL),
                    (Key::Tab, astarot_i18n::keys::cpui::safeguard::BACK),
                    (Key::Tab, words::STOP_ALL),
                ] {
                    draw(&mut ctx, &mut question, Some(key));
                    let tree = ctx.accessibility();
                    let (_, focused) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
                    assert_eq!(focused.label(), Some(name.to_string().as_str()), "{case}");
                    assert!(focused.bounds().is_some_and(inside), "{case} {name} {:?}", focused.bounds());
                }
                draw(&mut ctx, &mut question, Some(Key::Enter));
                assert_eq!(question.confirmed, 1, "{case}");
            }
        }
    }
}
