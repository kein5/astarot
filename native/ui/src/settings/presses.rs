//! What a press asks for, from a hotkey, a switch or the tray: the hotkeys' actions, the main
//! switches and the presses that wait for the core.
use super::*;
use crate::realtime::CaptureHold;

impl SettingsApp {
    /// The hotkey actions (the names in both hotkey tables) this screen can carry out. Only these are
    /// bound: a key bound for nothing would be taken from every other program for no effect.
    pub const SERVED_HOTKEYS: [&'static str; 17] = crate::hotkeys_page::SERVED;

    /// Carries out the hotkey action `action`, as pressing the control on the screen does.
    pub(super) fn press_hotkey(&mut self, action: &str) -> CommandEffect {
        if let Some(control) = TalkAction::from_hotkey(action) {
            if let Some(link) = &self.core_link {
                link.control_talk_ai(control, link.talk_ai().generation);
            }
            return CommandEffect::None;
        }
        match action {
            // Minimizes the window, or brings back the window this key minimized. A second
            // press before the window was minimized takes the first one back.
            "toggle_vrct_visibility" => match self.visibility_hotkey.press(self.main_minimized) {
                VisibilityPress::Restore => self.apply_command(AppCommand::ShowMainWindow),
                VisibilityPress::Minimize | VisibilityPress::Cancel => CommandEffect::None,
            },
            "swap_translation_languages" | "next_language_preset" => {
                if let Some(link) = self.core_link.as_ref().filter(|link| link.is_ready())
                    && !self.language_hotkey.is_pending()
                {
                    let context = link.backend().core().language_hotkey_context();
                    let expected = <Option<astarot_core::protocol::input::LanguageHotkeyRequest> as astarot_core::protocol::input::FromRequest>::from_request(&context);
                    let command = if action == "next_language_preset" {
                        astarot_core::dispatch::CoreCommand::NextLanguagePreset(expected)
                    } else {
                        astarot_core::dispatch::CoreCommand::SwapTranslationLanguages(expected)
                    };
                    self.language_hotkey.send_command(link, command);
                }
                CommandEffect::None
            }
            "stop_recognition_translation_tts" => {
                self.stop_recognition_translation_tts();
                CommandEffect::None
            }
            // The core answers a switch a moment later: a press in between starts from what
            // the press before it asked for, so two presses flip the switch twice.
            "toggle_translation" => {
                if let Some(realtime) = &self.realtime {
                    let now = Instant::now();
                    let snap = realtime.snapshot();
                    let on = self.translation_hotkey.press_tracked(
                        snap.translation_enabled,
                        snap.translation_pending_target,
                        now,
                    );
                    realtime.set_translation_enabled(on);
                    // The panel's switch waits for the same answer.
                    self.switches.note_asked(Feature::Translation, on, now);
                }
                CommandEffect::None
            }
            "toggle_tts" => {
                if let Some(realtime) = &self.realtime {
                    let now = Instant::now();
                    let snap = realtime.snapshot();
                    let pending = snap.tts_pending_target.or(snap.tts_server_starting.then_some(true));
                    let on = self.tts_hotkey.press_tracked(snap.tts_enabled, pending, now);
                    realtime.set_tts_enabled(on);
                    self.switches.note_asked(Feature::Tts, on, now);
                }
                CommandEffect::None
            }
            // The same presses as the control panel's two buttons and the tray menu's two items.
            "stop_all" => self.apply_command(AppCommand::StopAll),
            "stop_voice" => self.apply_command(AppCommand::StopSpeech),
            "toggle_voice_mute" => self.apply_command(AppCommand::ToggleMute),
            // The same presses as the control panel's switches, with their rules: a switch that
            // misses something is not turned on, and the panel shows why.
            "toggle_transcription_send" => self.press_switch(Feature::MicInput),
            "toggle_transcription_receive" => self.press_switch(Feature::Listening),
            "toggle_rvc" => self.press_switch(Feature::Rvc),
            "open_quick_chat" => CommandEffect::OpenQuickChat,
            // A saved phrase's key: the phrase is sent as typed text, or its audio plays.
            phrase if crate::saved_phrases_page::slot_number(phrase).is_some() => {
                if self.advanced.holds_messages(self.config.read(keys::LOGGER_FEATURE))
                    && !crate::saved_phrases_page::slot_of(&self.config.read_json(keys::SAVED_PHRASES), phrase).text.trim().is_empty()
                {
                    self.notices.add(Notice {
                        tone: NoticeTone::Warning,
                        text: astarot_i18n::keys::cpui::LOG_FOLDER_PENDING.to_string(),
                        key: "log_folder_pending".into(),
                        sticky: false,
                        replaces: None,
                    });
                } else if let Some(link) = self.core_link.clone() {
                    self.send_saved_phrase(&link, phrase);
                }
                CommandEffect::None
            }
            // An action this screen does not serve is never bound; one that arrives anyway does
            // nothing.
            _ => CommandEffect::None,
        }
    }

    fn hotkey_notice(&mut self, key: &str, text: String, success: bool) {
        self.notices.add(Notice {
            tone: if success { NoticeTone::Info } else { NoticeTone::Warning },
            text, key: key.into(), sticky: false, replaces: None,
        });
    }

    fn stop_recognition_translation_tts(&mut self) {
        use crate::core_link::project::ProjectStop;
        use astarot_i18n::keys::config_page::hotkeys;
        let now = Instant::now();
        let affected = [Feature::MicInput, Feature::Listening, Feature::Translation, Feature::Tts];
        if let Some(starts) = &mut self.input_starts {
            starts.inputs.retain(|feature| !affected.contains(feature));
        }
        for feature in affected {
            self.switches.forget_queued(feature);
            self.switches.note_asked(feature, false, now);
        }
        self.translation_hotkey.ask(false, now);
        self.tts_hotkey.ask(false, now);
        let Some(controller) = &self.realtime else {
            self.hotkey_notice("group_stop", hotkeys::STOP_UNCONFIRMED.to_string(), false);
            return;
        };
        let stop = controller.stop_recognition_translation_tts();
        self.group_stop = Some((stop, now + ProjectStop::TIMEOUT));
    }

    pub(super) fn poll_hotkey_actions(&mut self, link: &CoreLink) {
        use crate::core_link::project::StopProgress;
        use astarot_i18n::keys::config_page::hotkeys;
        if let Some(reply) = self.language_hotkey.poll(link) {
            let notice = reply.outcome.ok().and_then(|value| {
                let presets = value["presets"].as_array().map_or(std::slice::from_ref(&value), Vec::as_slice);
                presets.iter().map(|preset| {
                    let tab = preset["tab"].as_str()?;
                    let pair = crate::language_names::preset(preset["languages"].as_str()?);
                    let name = crate::language_settings::engine_label(preset["engine"].as_str()?);
                    Some(format!("{tab} · {pair} · {name}"))
                }).collect::<Option<Vec<_>>>()
            });
            let success = notice.is_some();
            let text = notice.map_or_else(|| hotkeys::LANGUAGE_REFUSED.to_string(), |lines| lines.join(" / "));
            if success { self.languages.refresh(); }
            self.hotkey_notice("language_hotkey", text, success);
        }
        if let Some((stop, deadline)) = &mut self.group_stop {
            let mic = self.realtime.as_ref().is_some_and(|controller| controller.mic_stopped());
            let progress = stop.poll_group(link, *deadline, mic);
            if progress == StopProgress::Waiting { return }
            self.group_stop = None;
            let success = matches!(progress, StopProgress::Confirmed(_));
            let text = if success { hotkeys::GROUP_STOPPED } else { hotkeys::STOP_UNCONFIRMED };
            self.hotkey_notice("group_stop", text.to_string(), success);
        }
    }

    /// Sends saved phrase `slot` unless an edit to that slot is still saving, unsaved, or failed
    /// to save, in which case a visible notice explains why the previous text was not sent.
    pub(super) fn send_saved_phrase(&mut self, link: &CoreLink, slot: &str) {
        if !crate::saved_phrases_page::is_on(&self.config) || !link.is_ready() {
            return;
        }
        self.message.observe_link(link);
        if self.message.needs_review() {
            self.platform.commands.send(AppCommand::OpenControlPanel);
            return;
        }
        if let Some(hold) = self.saved_phrases.send_hold(&self.config, link, slot) {
            if let Some(notice) = SavedPhrasesPage::hold_notice(slot, &hold) {
                self.notices.add(notice);
            }
            return;
        }
        let phrases = self.config.read(keys::SAVED_PHRASES);
        if let Some(phrase) = phrases.get(slot).filter(|s| s.draft && !s.text.trim().is_empty()) {
            if !self.message.text.is_empty() {
                self.message.text.push(' ');
            }
            self.message.text.push_str(&phrase.text);
            self.platform.commands.send(AppCommand::OpenControlPanel);
            return;
        }
        self.phrase_sender.send(&self.config, link, slot, &mut self.notices);
    }

    /// A feature switch pressed by its hotkey: the same press as on the control panel, with the
    /// state of this moment. Asks for no window.
    fn press_switch(&mut self, feature: Feature) -> CommandEffect {
        if let Some(link) = self.core_link.clone() {
            let now = Instant::now();
            let realtime_snap = self.realtime.as_ref().map(|realtime| realtime.snapshot());
            let inputs = SwitchInputs { realtime: realtime_snap.as_ref(), muted: self.voice.state().muted() };
            // The answers that came since the panel last drew, so the press starts from them.
            self.switches.poll(&link, now, &inputs);
            if !self.switches.is_queued(feature)
                && self.switches.is_known()
                && let Some(block) = self.switches.view(feature, &inputs, now).block
            {
                self.switches.explain(feature);
                self.tell_blocked(feature, block.words());
                return CommandEffect::None;
            }
            self.press_switch_with(feature, &link, &inputs, now);
        }
        CommandEffect::None
    }

    /// Why `feature` did not turn on, for a press that no panel shows the reason of.
    fn tell_blocked(&mut self, feature: Feature, words: String) {
        self.notices.add(Notice {
            tone: NoticeTone::Warning,
            text: words,
            key: format!("switch_blocked:{}", feature.id()),
            sticky: false,
            replaces: None,
        });
    }

    /// Starts the inputs of the workflow that the user turned on, once the core has said what each
    /// of them misses. Each start has the rules of its own switch. Anything started or stopped in
    /// the meantime ends the wait, so nothing starts late. Returns when to look again.
    fn start_inputs(&mut self) -> Option<Duration> {
        self.input_starts.as_ref()?;
        let controller = self.realtime.clone()?;
        // A stop from inside VR comes before the check of the epoch or after the starts.
        let _no_stop = controller.hold_stops();
        self.check_project_stop();
        let (link, now) = (controller.link().clone(), Instant::now());
        let snap = controller.snapshot();
        let inputs = SwitchInputs { realtime: Some(&snap), muted: self.voice.state().muted() };
        self.switches.poll(&link, now, &inputs);
        let core = controller.backend().core();
        let can_ask = InputStarts::can_ask(core, &self.switches);
        let Some(wanted) = InputStarts::due(&mut self.input_starts, core.delivery_epoch(), can_ask) else {
            return self.input_starts.is_some().then_some(Duration::from_millis(40));
        };
        let (start, blocked) = self.switches.startable(&wanted, &inputs, now);
        for feature in start {
            self.press_switch_with(feature, &link, &inputs, now);
        }
        for (feature, words) in blocked {
            if feature != Feature::MicInput || !self.tell_blocked_mic() {
                self.tell_blocked(feature, words);
            }
        }
        None
    }

    /// Polls user-registered models in the background while an apply/register/remove request is
    /// still waiting for its reply or the post-apply bundled-server proposal is switching, so
    /// leaving Advanced settings mid-apply still surfaces the switch proposal once the reply lands.
    pub(super) fn poll_background_user_models(&mut self, link: &CoreLink, now: Instant) -> Option<Duration> {
        if self.user_models.is_busy() || self.user_models.bundled_proposal().is_switching() {
            self.user_models.poll(link, self.platform.dialogs.as_ref(), now)
        } else {
            None
        }
    }

    /// Presses a switch, and tells the hotkeys of Translation and Text to speech what was asked:
    /// a hotkey pressed before the core answers then starts from it, and takes a start back
    /// where it would otherwise ask for it a second time.
    ///
    /// Returns `true` only when a switch request was actually sent (false if blocked by the
    /// log-folder guard or ignored by [`FeatureSwitches::press`]).
    pub(super) fn press_switch_with(&mut self, feature: Feature, link: &CoreLink, inputs: &SwitchInputs<'_>, now: Instant) -> bool {
        // The panel, tray and hotkey share this path. A stop must always get through.
        if feature == Feature::MicInput && self.mic_model_changing()
            && self.switches.view(feature, inputs, now).starts_capture()
        {
            self.notices.add(Notice {
                tone: NoticeTone::Warning,
                text: text::translation::APPLYING.to_string(),
                key: "mic_model_changing".into(),
                sticky: false,
                replaces: None,
            });
            return false;
        }
        if self.advanced.holds_messages(self.config.read(keys::LOGGER_FEATURE))
            && self.switches.view(feature, inputs, now).starts_capture()
        {
            self.notices.add(Notice {
                tone: NoticeTone::Warning,
                text: astarot_i18n::keys::cpui::LOG_FOLDER_CAPTURE_PENDING.to_string(),
                key: "log_folder_capture_pending".into(),
                sticky: false,
                replaces: None,
            });
            return false;
        }
        let pressed = self.switches.press(feature, link, self.realtime.as_deref(), inputs, now);
        if !pressed {
            return false;
        }
        match (feature, self.switches.asked_of(feature)) {
            (Feature::Translation, Some(target)) => self.translation_hotkey.ask(target, now),
            (Feature::Tts, Some(target)) => self.tts_hotkey.ask(target, now),
            _ => {}
        }
        true
    }

    /// What holds the inputs now, for a switch that is not of this window.
    pub(super) fn capture_hold(&mut self) -> CaptureHold {
        CaptureHold {
            log_folder: self.advanced.holds_messages(self.config.read(keys::LOGGER_FEATURE)),
            mic_model: self.mic_model_changing(),
        }
    }

    /// Whether Mic input waits for a change of its model.
    pub(super) fn mic_model_changing(&mut self) -> bool {
        self.transcription_page.downloads_mut().mic_model_changing()
            || self.downloads.mic_model_changing()
            || self.user_models.mic_model_changing()
    }

    /// Makes the press that waited for the core's first answers, once they are in.
    fn press_queued_switch(&mut self, link: &CoreLink, inputs: &SwitchInputs<'_>, now: Instant) {
        for feature in self.switches.take_queued(inputs, now) {
            self.press_switch_with(feature, link, inputs, now);
        }
    }

    /// Stop speech and Mute as the core has them now, for the control panel and the tray menu.
    pub fn voice(&self) -> &VoiceControls {
        &self.voice
    }

    /// Advance a project change without drawing a window. Returns the next timer delay.
    pub fn poll_project_switch(&mut self) -> Option<Duration> {
        let controller = self.realtime.as_ref()?;
        let switching = self.io_flow.finish_switch(controller);
        if self.io_flow.take_overtaken() {
            self.node_graph.stop_overtaken();
            self.recovery = None;
        }
        // Something was started or stopped since, here or inside VR. That is what there is to tell.
        let last = controller.last_stop().get().map(|(stop, _)| stop);
        if self.node_graph.told_stop().is_some_and(|told| last != Some(told)) {
            self.node_graph.retire_stop_result();
            self.io_flow.stop_report = None;
        }
        if let Some(starts) = self.io_flow.take_starts() {
            self.input_starts = Some(starts);
        }
        let starting = self.start_inputs();
        self.poll_recovery();
        if switching {
            Some(Duration::from_millis(30))
        } else {
            self.node_graph.recovery.pending.then_some(Duration::from_millis(40)).or(starting)
        }
    }

    pub(super) fn check_project_stop(&mut self) {
        if let Some(controller) = &self.realtime {
            let epoch = controller.backend().core().delivery_epoch();
            if self.project_epoch != epoch {
                self.project_epoch = epoch;
                self.translation_hotkey = Default::default();
                self.tts_hotkey = Default::default();
                self.switches.cancel_project_starts();
            }
        }
    }

    /// [Self::read_voice], then the presses that waited for the core's first answers, once they
    /// are in. Returns how long until there is something to do again, or nothing without a core.
    pub fn sync_voice(&mut self) -> Option<Duration> {
        self.check_project_stop();
        let hold = self.capture_hold();
        if let Some(realtime) = &self.realtime {
            realtime.hold_capture(hold);
        }
        let wait = self.read_voice();
        // A stop from inside VR comes before this check or after the presses, never between them.
        let realtime = self.realtime.clone();
        let _no_stop = realtime.as_ref().map(|realtime| realtime.hold_stops());
        self.check_project_stop();
        self.press_waiting();
        wait
    }

    /// Takes what the core answered about the voice, reads its state again when that is a
    /// second old, and tells the tray menu what its two voice items can do. Makes no press: a
    /// command in the inbox may still take back one that waits. Returns how long until there is
    /// something to do again, or nothing without a core.
    pub(super) fn read_voice(&mut self) -> Option<Duration> {
        let link = self.core_link.clone()?;
        let now = Instant::now();
        self.hear_notices(&link);
        self.voice.poll(&link, now);
        for code in self.voice.take_unread() {
            self.notices.add(crate::notices::unread_notice(code.as_deref()));
        }
        self.tell_tray(self.voice.state().tray_voice(link.is_ready()), now);
        Some(self.voice.next_poll(now))
    }

    /// Makes the presses that waited for the core's first answers, once they are in. Only after
    /// the inbox's commands: a second press there takes a waiting one back before it is sent.
    pub(super) fn press_waiting(&mut self) {
        let Some(link) = self.core_link.clone() else { return };
        let now = Instant::now();
        // A switch pressed by its hotkey is answered here too, with no panel open: the voice
        // changer's start goes on once the core has named the microphone to convert.
        if self.switches.is_waiting() {
            let realtime_snap = self.realtime.as_ref().map(|realtime| realtime.snapshot());
            let inputs = SwitchInputs { realtime: realtime_snap.as_ref(), muted: self.voice.state().muted() };
            self.switches.poll(&link, now, &inputs);
            self.press_queued_switch(&link, &inputs, now);
        }
    }
}
