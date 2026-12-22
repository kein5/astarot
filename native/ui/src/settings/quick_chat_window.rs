//! The Quick Chat window as the settings screen's app opens, draws and closes it.
use super::*;

impl SettingsApp {
    /// What the Quick Chat window opens with: the main window's look, above every other window,
    /// out of the taskbar, with the keyboard, in the middle of the primary monitor's work area
    /// where that is known.
    pub(super) fn quick_chat_options(&self) -> cpui::Options {
        let mut options = self.main_window_options.clone().unwrap_or_default();
        options.title = astarot_i18n::keys::cpui::CHAT_WINDOW.to_string();
        options.size = crate::quick_chat::SIZE;
        options.min_size = Some(crate::quick_chat::MIN_SIZE);
        options.max_size = None;
        options.position = self.platform.chrome.work_area().map(|area| area.centre(crate::quick_chat::SIZE));
        options.decorations = true;
        options.integrated_title_bar = false;
        options.fullscreen = false;
        options.resizable = true;
        // Above a game, even one in full screen; the window takes no place in the taskbar.
        options.always_on_top = true;
        options.skip_taskbar = true;
        options.focused = true;
        options
    }

    /// The Quick Chat window has closed: its message box is left.
    pub(super) fn quick_chat_closed(&mut self) {
        self.quick_chat_theme = None;
        self.quick_chat.closed();
        if let Some(link) = self.core_link.clone() {
            self.quick_message.left(&link);
        }
    }

    /// Whether the Quick Chat window is still waiting for the core's answer to its message.
    pub fn quick_chat_sending(&self) -> bool {
        self.quick_message.is_sending()
    }

    /// What is typed in the Quick Chat window.
    pub fn quick_chat_draft(&self) -> &str {
        &self.quick_message.text
    }

    /// A frame of the Quick Chat window.
    pub(super) fn quick_chat_ui(&mut self, ui: &mut Ui<'_>) {
        let cpui_theme = self.theme.to_cpui_theme();
        if self.quick_chat_theme != Some(cpui_theme) {
            self.quick_chat_theme = Some(cpui_theme);
            ui.set_themes(cpui_theme, cpui_theme);
            ui.set_appearance(Appearance::Dark);
        }
        let link = self.core_link.clone();
        let rules = SendRules::from_settings(&self.config.read(keys::SEND_MESSAGE_BUTTON_TYPE), self.config.read(keys::AUTO_CLEAR_MESSAGE_BOX));
        // The answer to the message on its way. Taken, it is cleared from the field where the
        // settings say so; refused, it stays there with the reason.
        if let Some(link) = &link
            && let Some(handled) = self.quick_message.poll(link)
        {
            self.quick_sent_at = None;
            if handled && rules.clear_on_send {
                self.quick_message.text.clear();
            }
        }
        let now = Instant::now();
        let ready = link.as_ref().is_some_and(|link| link.is_ready());
        let failure = self.quick_message.failure().map(str::to_owned);
        let state = if self.quick_message.is_sending() {
            // The answer is looked for in the frames that follow.
            ui.request_repaint_after(Duration::from_millis(50));
            match self.quick_sent_at {
                Some(sent) if now.saturating_duration_since(sent) >= crate::quick_chat::UNCONFIRMED_AFTER => QuickChatState::Unconfirmed,
                _ => QuickChatState::Sending,
            }
        } else if !ready {
            // The window says so until the core is ready, and sees when it is.
            ui.request_repaint_after(Duration::from_millis(250));
            QuickChatState::NotReady
        } else if self.advanced.holds_messages(self.config.read(keys::LOGGER_FEATURE)) {
            ui.request_repaint_after(Duration::from_millis(50));
            QuickChatState::WaitingForLogs
        } else if let Some(failure) = failure.as_deref() {
            QuickChatState::Refused(failure)
        } else {
            QuickChatState::Idle
        };
        let theme = self.theme;
        let mut draft = std::mem::take(&mut self.quick_message.text);
        let actions = self.quick_chat.show(ui, &QuickChatContext { theme: &theme, enter_sends: rules.enter_sends, state }, &mut draft);
        self.quick_message.text = draft;
        for action in actions {
            match action {
                QuickChatAction::Send => {
                    // The field is emptied once the core has taken the message, not before: a
                    // message it does not take stays where it was typed.
                    let keep = SendRules { clear_on_send: false, ..rules };
                    if let Some(link) = &link
                        && self.quick_message.submit(link, keep)
                    {
                        self.quick_sent_at = Some(now);
                    }
                    ui.request_repaint();
                }
                QuickChatAction::Edit => {
                    self.quick_message.resume_editing();
                    self.quick_sent_at = None;
                    ui.request_repaint();
                }
                QuickChatAction::Close => {
                    self.quick_chat_closed();
                    ui.close_window();
                    return;
                }
            }
        }
    }
}
