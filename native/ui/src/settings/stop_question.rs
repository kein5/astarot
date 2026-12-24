//! The question before Stop all: the main window's bar, the switch of a running workflow, the
//! control panel, the tray menu and the hotkey all ask it, so that none of them ends a recording by
//! one press.
//!
//! Quitting stops everything too, so it asks in the same way (decided on 2026-12-24).
use super::*;
use crate::confirm::{QUIT, STOP_ALL};
use astarot_core::controller::Core;
use astarot_i18n::keys::cpui::safeguard;
use astarot_i18n::keys::{companion, io_flow as words, node_graph::sidebar};

/// How often the open question looks again at what runs.
pub(crate) const LOOK_AGAIN: Duration = Duration::from_millis(500);

/// The window that asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AskedIn {
    Main,
    Panel,
}

#[derive(Debug)]
pub(super) struct StopQuestion {
    place: AskedIn,
    /// It is about quitting, which ends the app too.
    quits: bool,
    /// Whether the window has opened the dialog. Gone after that, it was answered or taken back.
    shown: bool,
    /// Kept from the last look: the downloads cannot be read while they change.
    downloading: bool,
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
    fn list(&self) -> Option<String> {
        let switches = Feature::ALL.into_iter().zip(self.switches).map(|(feature, on)| (on, feature.label()));
        let rest = [
            (self.talk, config_page::side_menu_labels::TALK_AI),
            (self.chat, words::STOP_CHAT),
            (self.phrase, words::STOP_PHRASE),
            (self.downloads, sidebar::DOWNLOADS),
            (self.servers, sidebar::SERVERS),
            (self.files, words::STOP_FILES),
        ];
        let names: Vec<_> = switches.chain(rest).filter(|(on, _)| *on).map(|(_, name)| name.to_string()).collect();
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

impl SettingsApp {
    /// Asks in `place` whether to stop everything. Returns false where there is nothing to ask:
    /// no core, or a stop that is already on its way.
    pub(super) fn ask_stop(&mut self, place: AskedIn) -> bool {
        if self.realtime.is_none() || self.io_flow.stopping_all() {
            return false;
        }
        if place == AskedIn::Main {
            // One question at a time. The other one is about edits, which stay as they are.
            self.node_graph.keep_editing();
        }
        // Asked anew also while it is open: the window may have closed with its dialog since.
        self.stop_question = Some(StopQuestion { place, quits: false, shown: false, downloading: false });
        true
    }

    /// Asks in `place` whether to quit, and brings that window to the front. Unsaved edits have a
    /// question of their own, which leads back to them too: it stands alone while nothing would be
    /// cut short, and follows this one otherwise.
    pub(super) fn ask_to_quit(&mut self, place: AskedIn) -> CommandEffect {
        if self.node_graph.has_unsaved_changes() && !self.work_in_progress() {
            self.may_leave_workflow(NodeGraphAction::Quit);
            return self.apply_command(AppCommand::ShowMainWindow);
        }
        if place == AskedIn::Main {
            self.node_graph.keep_editing();
        }
        self.stop_question = Some(StopQuestion { place, quits: true, shown: false, downloading: false });
        match place {
            AskedIn::Main => self.apply_command(AppCommand::ShowMainWindow),
            AskedIn::Panel => CommandEffect::OpenControlPanel,
        }
    }

    /// The tray menu's Quit. A question that the control panel already shows stays there.
    pub(super) fn ask_to_quit_from_outside(&mut self) -> CommandEffect {
        self.ask_to_quit(self.stop_question.as_ref().map_or(AskedIn::Main, |asked| asked.place))
    }

    /// The press of the hotkey or in the tray menu, from whatever program has the keyboard: the
    /// window that asks comes to the front. A question the control panel already shows stays there.
    pub(super) fn ask_stop_from_outside(&mut self) -> CommandEffect {
        let place = self.stop_question.as_ref().map_or(AskedIn::Main, |asked| asked.place);
        match place {
            _ if !self.ask_stop(place) => CommandEffect::None,
            AskedIn::Main => self.apply_command(AppCommand::ShowMainWindow),
            AskedIn::Panel => CommandEffect::OpenControlPanel,
        }
    }

    /// Takes the question back when the window that asks it goes.
    pub(super) fn drop_stop_question(&mut self, place: AskedIn) {
        self.stop_question.take_if(|asked| asked.place == place);
    }

    /// Draws the question over everything else in the window of `place`, and stops or quits once it
    /// is confirmed. Until then nothing has changed.
    pub(super) fn confirm_stop(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, place: AskedIn) {
        let mut asked = self.stop_question.take_if(|asked| asked.place == place)
            .filter(|asked| asked.quits || self.realtime.is_some() && !self.io_flow.stopping_all());
        // One question at a time: the one that is not asked goes.
        for (key, quits) in [(STOP_ALL, false), (QUIT, true)] {
            if ui.is_dialog_open(key) && asked.as_ref().is_none_or(|asked| asked.quits != quits) {
                ui.close_dialog(key);
            }
        }
        let Some(asked) = &mut asked else { return };
        let (key, title, confirm) = if asked.quits {
            (QUIT, safeguard::QUIT, companion::MENU_QUIT)
        } else {
            (STOP_ALL, words::STOP_QUESTION, words::STOP_ALL)
        };
        if !std::mem::replace(&mut asked.shown, true) {
            ui.open_dialog(key);
        }
        let core = self.realtime.as_ref().map(|controller| Arc::clone(controller.backend().core()));
        if let Some(idle) = core.as_ref().and_then(|core| core.workflow_downloads_idle()) {
            asked.downloading = !idle;
        }
        let detail = if asked.quits { self.what_a_quit_ends(core.as_deref()) } else { core.map(|core| what_stops(&core, asked.downloading)) };
        if crate::confirm::ask(ui, theme, key, &title.to_string(), detail.as_deref(), &confirm.to_string()) {
            if !asked.quits {
                self.stop_from_desktop();
                // Start background polling even if this was the window's last frame.
                ui.waker().wake();
            } else if self.may_leave_workflow(NodeGraphAction::Quit) {
                self.ending = Some(Ending::Quit);
            } else {
                // The question about the edits is in the main window.
                self.platform.commands.send(AppCommand::ShowMainWindow);
            }
            ui.request_repaint();
        } else if ui.is_dialog_open(key) {
            ui.request_repaint_after(LOOK_AGAIN);
            self.stop_question = Some(StopQuestion { ..*asked });
        }
    }

    /// What quitting would cut short, for the question before it. Nothing where nothing would be.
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
                ui.open_dialog(STOP_ALL);
            }
            let (question, confirm) = (words::STOP_QUESTION.to_string(), words::STOP_ALL.to_string());
            self.confirmed += usize::from(crate::confirm::ask(ui, &self.theme, STOP_ALL, &question, Some(&self.detail), &confirm));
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
