//! What the settings screen reads from the settings and writes to them: the values its fields hold,
//! the saves the fields and choices ask for, and how a save went.
use super::*;

impl SettingsApp {
    /// Selects an enumerated compute device by `(device, device_index)` and writes it to `Config`.
    /// Returns `false` if no enumerated device matches.
    pub fn select_compute_device(&mut self, device: &str, device_index: u32) -> bool {
        let Some(found) = self
            .compute_devices
            .iter()
            .find(|d| d.device == device && d.device_index == device_index)
        else {
            return false;
        };
        self.selected_compute_device_key = compute_device_key(found);
        self.commit_compute_device();
        true
    }

    /// Selects a compute quantization type supported by the active compute device and writes it
    /// to `Config`. Returns `false` if the type is not offered for the active device.
    pub fn select_compute_type(&mut self, compute_type: &str) -> bool {
        if !self
            .compute_type_options
            .iter()
            .any(|(value, _)| value == compute_type)
        {
            return false;
        }
        self.compute_type = compute_type.to_string();
        self.commit_compute_type();
        true
    }

    /// Returns the formatted display string for a key in the settings overview list, if present.
    pub fn config_row_display(&self, key: &str) -> Option<&str> {
        self.config_rows
            .iter()
            .find(|row| row.key == key)
            .map(|row| row.display.as_str())
    }

    /// Returns the backup path created if a malformed `config.json` was moved aside at start-up.
    pub fn unreadable_backup(&self) -> Option<&Path> {
        self.unreadable_backup.as_deref()
    }

    /// Returns the status tone and message displayed in the status bar, prioritizing any active
    /// persistence failure until core reports recovery.
    pub fn effective_status(&self) -> (ReadoutTone, String) {
        if let Some(ref reason) = self.active_save_failure {
            (ReadoutTone::Failed, format_save_failure_message(reason))
        } else {
            (self.status_tone, self.status_message.clone())
        }
    }

    /// Synchronizes UI persistence state directly from `Config::persistence_status()` so delayed
    /// background callbacks can never resurrect a stale failure warning after recovery.
    pub fn poll_persistence_status(&mut self) {
        let status = self.config.persistence_status();
        let was_failed = self.active_save_failure.is_some();
        self.active_save_failure = status.failure_reason;
        if self.active_save_failure.is_none() && !self.config.holds_unsaved_change() {
            self.pending_rows.clear();
        }
        if was_failed && self.active_save_failure.is_none() {
            self.last_error = None;
            self.status_tone = ReadoutTone::Active;
            self.status_message = tr!(text::status::SAVE_RECOVERED).to_string();
        }

        let callback_backup = self
            .save_state
            .lock()
            .ok()
            .and_then(|guard| guard.backup_notified.clone());
        let backup = status.unreadable_backup.or(callback_backup);
        if backup.is_some() && self.unreadable_backup != backup {
            self.unreadable_backup = backup;
            if self.active_save_failure.is_none()
                && let Some(ref path) = self.unreadable_backup
            {
                self.status_tone = ReadoutTone::Warning;
                self.status_message = format_unreadable_backup_message(path);
            }
        }
    }

    /// Triggers an explicit synchronous save via `Config::try_save_now()` and updates the UI
    /// status according to the verified outcome.
    pub fn save_now(&mut self) -> SaveOutcome {
        let outcome = self.config.try_save_now();
        self.poll_persistence_status();
        if let Some(reason) = self.active_save_failure.clone() {
            self.status_tone = ReadoutTone::Failed;
            self.status_message = format_save_failure_message(&reason);
        } else {
            match &outcome {
                SaveOutcome::Saved => {
                    self.save_count += 1;
                    self.last_error = None;
                    self.status_tone = ReadoutTone::Active;
                    self.status_message =
                        tr!(text::developer::SAVED_NOW, saves = self.save_count).to_string();
                    self.refresh_config_rows();
                }
                SaveOutcome::LoadBlocked | SaveOutcome::Failed { .. } => {
                    // Another save already recovered core's persistence state after this call
                    // returned; keep the authoritative recovered status instead of resurrecting
                    // the stale failure.
                    self.last_error = None;
                    self.status_tone = ReadoutTone::Active;
                    self.status_message = tr!(text::status::SAVE_RECOVERED).to_string();
                    self.refresh_config_rows();
                }
            }
        }
        outcome
    }

    /// Reloads every field and the overview list from `astarot_core::config::Config`.
    pub fn sync_from_config(&mut self) {
        let appearance = self.config.appearance();
        let translation = self.config.translation();
        let messages = self.config.messages();
        let app_cfg = self.config.app();

        self.llm_instructions = translation.llm_instructions.clone();
        self.persisted_llm_instructions = translation.llm_instructions;
        self.llm_instructions_edit_base = None;
        self.llm_instructions_problem = None;

        let raw_devices = self.config.read(keys::SELECTABLE_COMPUTE_DEVICE_LIST);
        self.compute_devices = raw_devices.iter().map(ComputeDevice::from_stored).collect();
        if self.compute_devices.is_empty() {
            self.compute_devices.push(ComputeDevice::cpu());
        }
        self.compute_device_options = compute_device_options(&self.compute_devices);
        let selected_device = translation.compute_device;
        let selected_key = compute_device_key(&selected_device);
        if !self
            .compute_device_options
            .iter()
            .any(|(key, _)| key == &selected_key)
        {
            self.compute_devices.push(selected_device.clone());
            self.compute_device_options = compute_device_options(&self.compute_devices);
        }
        self.selected_compute_device_key = selected_key.clone();
        self.persisted_compute_device_key = selected_key;
        self.compute_type = translation.compute_type.clone();
        self.persisted_compute_type = translation.compute_type;
        self.compute_type_options =
            build_compute_type_options(&selected_device.compute_types, &self.compute_type);

        // A saved font that is still the core's default is no choice of the user's: the select
        // shows the first option, and nothing is written until the user picks another.
        let chosen = chosen_family(&appearance.font_family, schema::FONT_FAMILY_DEFAULT).to_string();
        self.font_family = chosen.clone();
        self.persisted_font_family = chosen;
        self.font_options = build_font_options(&self.font_family, &self.font_config.strategy);
        self.font_config = FontConfig::from_user_family(&self.font_family)
            .with_strategy(self.font_config.strategy.clone());

        let scaling = u32::try_from(appearance.ui_scaling).unwrap_or(100);
        self.ui_scaling = scaling;
        self.persisted_ui_scaling = scaling;
        // The theme and the value it is compared with come from the same read.
        self.theme = theme_of(&appearance, self.platform.accessibility.prefers_reduced_motion());
        self.applied_theme = appearance.theme.clone();

        self.foreground = appearance.foreground;
        self.auto_clear_message_box = messages.auto_clear_message_box;
        self.show_resend_button = appearance.show_resend_button;
        self.check_software_updates = app_cfg.check_software_updates;

        self.refresh_config_rows();
    }

    pub(super) fn refresh_config_rows(&mut self) {
        let values = self.config.values();
        let mut rows: Vec<ConfigRow> = values
            .into_iter()
            .map(|(key, val)| {
                let formatted = format_config_value(&key, &val);
                let display = format!("{key} = {formatted}");
                ConfigRow { key, display }
            })
            .collect();
        rows.sort_by(|a, b| a.key.cmp(&b.key));
        self.config_rows = rows;
        if let Some(sel) = self.selected_row
            && sel >= self.config_rows.len()
        {
            self.selected_row = None;
        }
    }

    pub(super) fn record_row_change(&mut self, row: &'static str, description: impl Into<String>) {
        self.pending_rows.insert(row);
        self.record_write_ok(description);
    }

    pub(super) fn record_write_ok(&mut self, description: impl Into<String>) {
        self.last_error = None;
        self.status_tone = ReadoutTone::Active;
        self.status_message = description.into();
        self.refresh_config_rows();
    }

    pub(super) fn record_write_err(&mut self, key_name: &str, detail: Key) {
        let msg = tr!(text::status::CHANGE_FAILED, setting = key_name, detail = detail.to_string())
            .to_string();
        self.last_error = Some(msg.clone());
        self.status_tone = ReadoutTone::Failed;
        self.status_message = msg;
    }

    /// Saves where the main window is (`MAIN_WINDOW_GEOMETRY`) as the Tauri app does: its outer
    /// rectangle in physical pixels, so either app opens the window where the other left it.
    /// Nothing is said when it works: the user moved a window, and did not change a setting.
    /// Handed to a thread of its own ([`PlaceSaver`]): this frame does not wait for the file.
    pub(super) fn save_window_place(&mut self, rect: WindowRect) {
        self.place_saver.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).save(&self.config, rect);
    }

    /// Carries out what the instructions' field asked for in this frame, as the Tauri app's
    /// field does (`EntryWithSaveButton`): Enter and leaving the field save what is typed, and
    /// Escape puts the saved text back. Typing alone saves nothing.
    pub(super) fn commit_llm_instructions(&mut self) {
        if self.llm_instructions_request.is_some() {
            // What is saved now, not what this screen once read: Enter on text equal to an older
            // save still writes it, and Escape puts the newest save back.
            self.persisted_llm_instructions = self.config.translation().llm_instructions;
        }
        match self.llm_instructions_request.take() {
            // A field nobody typed in holds nothing to save: tabbing through it must not write
            // the text it shows over instructions saved elsewhere since.
            Some(FieldRequest::Leave) if self.llm_instructions_edit_base.is_none() => {}
            // Enter is the user's own word for "save this": also for text that was not typed
            // now, when the instructions saved have changed elsewhere.
            Some(FieldRequest::Save | FieldRequest::Leave) => self.save_llm_instructions(),
            Some(FieldRequest::Revert) => {
                self.llm_instructions = self.persisted_llm_instructions.clone();
                self.llm_instructions_edit_base = None;
                self.llm_instructions_problem = None;
            }
            None => {}
        }
    }

    /// Saves the instructions typed, unless they are what is saved already. Text the core would
    /// refuse (more than one line of 500 characters) is not sent: what is wrong is said under
    /// the field, in the words of the Tauri app, and stays until the text changes.
    fn save_llm_instructions(&mut self) {
        if self.llm_instructions == self.persisted_llm_instructions {
            // Nothing of the field's own is left: the next change starts from what is saved then.
            self.llm_instructions_edit_base = None;
            return;
        }
        let count = self.llm_instructions.chars().count();
        let refused = count > schema::LLM_INSTRUCTIONS_MAX_CHARS || self.llm_instructions.chars().any(char::is_control);
        let saved = !refused
            && match self.config.write(keys::LLM_TRANSLATION_INSTRUCTIONS, self.llm_instructions.clone()) {
                Ok(stored) => {
                    // The field shows what is saved: the core answers with the setting as it
                    // stands, which another writer may have changed in the same moment.
                    self.llm_instructions.clone_from(&stored);
                    self.persisted_llm_instructions = stored;
                    self.llm_instructions_edit_base = None;
                    true
                }
                Err(_) => false,
            };
        if saved {
            self.llm_instructions_problem = None;
            self.record_row_change(crate::translation_page::rows::INSTRUCTIONS, tr!(text::status::INSTRUCTIONS_CHANGED).to_string());
        } else if count > schema::LLM_INSTRUCTIONS_MAX_CHARS {
            // The shared Tauri locale text says "500"; keep it in step with the schema limit.
            const _: () = assert!(schema::LLM_INSTRUCTIONS_MAX_CHARS == 500);
            self.llm_instructions_problem =
                Some(tr!(instructions_error::INVALID, count = count).to_string());
        } else {
            // Short enough, and still refused: a tab or another control character, which a paste
            // can bring in. Saying "make it shorter" would send the user the wrong way.
            self.llm_instructions_problem =
                Some(tr!(text::translation::INSTRUCTIONS_CONTROL_CHARACTERS).to_string());
        }
    }

    /// Saves what is typed when the screen is left (the window closes, the app quits or starts
    /// again). Nobody pressed a key for this save, so it gives way to a newer one: if the saved
    /// instructions are no longer the ones that were saved when the text here was first changed,
    /// another writer changed them after it was typed, and theirs stay saved. The text stays in
    /// the field: a window that only hides to the tray shows it again, for the user to save
    /// (Enter) or to give up (Escape, which puts the newer instructions in). Ones changed
    /// before the typing began are older than the text, which is saved.
    pub(super) fn save_llm_instructions_on_leaving(&mut self) {
        // The window may be made anew, with focus nowhere: that is not the user leaving the
        // field, and must not save what this leaves unsaved.
        self.llm_instructions_focused = false;
        let Some(base) = self.llm_instructions_edit_base.clone() else {
            return;
        };
        let live = self.config.translation().llm_instructions;
        if live != base {
            self.persisted_llm_instructions = live;
            return;
        }
        // A save that is refused keeps the text in the field and what it was typed against.
        self.persisted_llm_instructions = base;
        self.save_llm_instructions();
    }

    pub(super) fn commit_compute_device(&mut self) {
        if self.selected_compute_device_key == self.persisted_compute_device_key {
            return;
        }
        let Some(chosen) = self
            .compute_devices
            .iter()
            .find(|dev| compute_device_key(dev) == self.selected_compute_device_key)
            .cloned()
        else {
            return;
        };
        match self
            .config
            .write(keys::SELECTED_TRANSLATION_COMPUTE_DEVICE, chosen)
        {
            Ok(stored) => {
                let key = compute_device_key(&stored);
                self.selected_compute_device_key = key.clone();
                self.persisted_compute_device_key = key;
                // Reconcile compute type against the newly selected device's supported types.
                let next_type = if stored.compute_types.iter().any(|t| t == &self.compute_type) {
                    self.compute_type.clone()
                } else if stored.compute_types.iter().any(|t| t == "auto") {
                    "auto".to_string()
                } else {
                    stored
                        .compute_types
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "auto".to_string())
                };
                if next_type != self.persisted_compute_type {
                    if let Ok(saved_type) = self
                        .config
                        .write(keys::SELECTED_TRANSLATION_COMPUTE_TYPE, next_type.clone())
                    {
                        self.compute_type = saved_type.clone();
                        self.persisted_compute_type = saved_type;
                    }
                } else {
                    self.compute_type = next_type;
                }
                self.compute_type_options =
                    build_compute_type_options(&stored.compute_types, &self.compute_type);
                let device = &stored.device_name;
                self.record_row_change("translation.compute_device", if stored.restart_required {
                    tr!(text::status::COMPUTE_DEVICE_CHANGED_RESTART, device = device).to_string()
                } else {
                    tr!(text::status::COMPUTE_DEVICE_CHANGED, device = device).to_string()
                });
            }
            Err(_) => {
                self.selected_compute_device_key = self.persisted_compute_device_key.clone();
                self.record_write_err(
                    &config_page::translation::translation_compute_device::LABEL.to_string(),
                    text::status::REFUSED_COMPUTE_DEVICE,
                );
            }
        }
    }

    pub(super) fn commit_compute_type(&mut self) {
        if self.compute_type == self.persisted_compute_type {
            return;
        }
        let next = self.compute_type.clone();
        match self
            .config
            .write(keys::SELECTED_TRANSLATION_COMPUTE_TYPE, next)
        {
            Ok(stored) => {
                self.compute_type = stored.clone();
                self.persisted_compute_type = stored.clone();
                self.record_row_change("translation.compute_type",
                    tr!(text::status::COMPUTE_TYPE_CHANGED, compute_type = stored).to_string(),
                );
            }
            Err(_) => {
                self.compute_type = self.persisted_compute_type.clone();
                self.record_write_err(
                    &compute_text::LABEL_TYPE.to_string(),
                    text::status::REFUSED_COMPUTE_TYPE,
                );
            }
        }
    }

    pub(super) fn commit_font_family(&mut self) {
        if self.font_family == self.persisted_font_family {
            return;
        }
        match self.config.write(keys::FONT_FAMILY, self.font_family.clone()) {
            Ok(stored) => {
                self.persisted_font_family = stored.clone();
                self.font_config = FontConfig::from_saved_family(&stored, schema::FONT_FAMILY_DEFAULT)
                    .with_strategy(self.font_config.strategy.clone());
                self.record_row_change("display.font",
                    tr!(text::status::FONT_CHANGED, font = font_summary(&self.font_config))
                        .to_string(),
                );
            }
            Err(_) => {
                self.font_family = self.persisted_font_family.clone();
                self.record_write_err(&config_page::appearance::font_family::LABEL.to_string(), text::status::REFUSED_VALUE);
            }
        }
    }

    /// Whether the saved font is another than the one the app started with. The fonts are
    /// loaded when the app starts, so the choice shows from the next start; choosing the
    /// starting font again leaves nothing to wait for.
    pub fn font_waits_for_restart(&self) -> bool {
        self.persisted_font_family != self.startup_font_family
    }

    /// Whether the saved translation device works only once the app has started again (one
    /// set up during this run).
    pub fn compute_device_waits_for_restart(&self) -> bool {
        self.compute_devices
            .iter()
            .find(|device| compute_device_key(device) == self.persisted_compute_device_key)
            .is_some_and(|device| device.restart_required)
    }

    pub(super) fn commit_ui_scaling(&mut self, ui: &mut Ui<'_>) {
        if self.ui_scaling == self.persisted_ui_scaling {
            return;
        }
        match self
            .config
            .write(keys::UI_SCALING, i64::from(self.ui_scaling))
        {
            Ok(stored) => {
                let stored_u32 = u32::try_from(stored).unwrap_or(self.ui_scaling);
                self.ui_scaling = stored_u32;
                self.persisted_ui_scaling = stored_u32;
                let (theme, applied) = theme_and_saved(&self.config, self.platform.accessibility.prefers_reduced_motion());
                self.theme = theme;
                self.applied_theme = applied;
                ui.set_theme(self.theme.to_cpui_theme());
                self.record_row_change("display.scaling",
                    tr!(text::status::SCALING_CHANGED, percent = stored).to_string(),
                );
            }
            Err(_) => {
                self.ui_scaling = self.persisted_ui_scaling;
                self.record_write_err(&config_page::appearance::ui_size::LABEL.to_string(), text::status::REFUSED_RANGE);
            }
        }
    }
}
