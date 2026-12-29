use super::*;
use astarot_core::protocol::input::{
    TalkAiAvatarCornerInput, TalkAiAvatarModelInput, TalkAiAvatarSizeInput,
};
use astarot_i18n::keys::{path_picker, talk_ai::avatar as text_avatar};
use astarot_platform::{
    DialogKey, DialogOutcome, DialogService, FileFilter, PickKind, PickRequest,
};

use crate::setting_rows::land;

const FILE: &str = rows::AVATAR_MODEL;
const SWITCH: &str = rows::AVATAR_OVERLAY;

impl TalkAiPage {
    pub(super) fn avatar(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        page: &mut PageUi<'_>,
        config: &Config,
        edit: Option<&CoreLink>,
        dialogs: &dyn DialogService,
    ) {
        use text_avatar::{corner, enable, model, size};
        let key = DialogKey::new(FILE);
        if let Some(link) = edit
            && let Some(answer) = dialogs.take_outcome(&key)
        {
            self.picker_error = match answer {
                DialogOutcome::Picked(paths) => match paths.first().and_then(|p| p.to_str()) {
                    Some(path) if path.chars().count() > 1024 => Some(model::TOO_LONG),
                    Some(path) if !path.to_ascii_lowercase().ends_with(".vrm") => {
                        Some(model::NOT_VRM)
                    }
                    Some(path) if astarot_core::controller::talk_ai::valid_avatar_model(path) => {
                        self.writes.send_command(
                            link,
                            FILE,
                            CoreCommand::SetTalkAiAvatarModel(Some(TalkAiAvatarModelInput(path.to_owned()))),
                        );
                        None
                    }
                    _ => Some(model::INVALID),
                },
                DialogOutcome::Unavailable => Some(path_picker::FILE_PICKER_UNAVAILABLE),
                DialogOutcome::Cancelled => None,
            };
        }
        segal_cpui::view!(ui, theme, {
            <setting_group title={&text_avatar::TITLE.to_string()}>
                {
                    switch_row(
                        ui,
                        theme,
                        page,
                        &mut self.writes,
                        edit,
                        SwitchRow {
                            id: SWITCH,
                            name: "talk_ai_avatar_overlay",
                            label: enable::LABEL,
                            description: Some(enable::DESC),
                            on: config.read(keys::TALK_AI_AVATAR_OVERLAY),
                            blocked: None,
                        },
                    );
                    let saved = config.read(keys::TALK_AI_AVATAR_MODEL);
                    let file = std::path::Path::new(&saved)
                        .file_name()
                        .and_then(|v| v.to_str())
                        .map(str::to_owned)
                        .unwrap_or_else(|| model::NONE.to_string());
                    let model_desc = model::DESC.to_string();
                    let button_desc = format!("{file} {model_desc}");
                    page.row(ui, FILE, 0.0, |ui, page| {
                        setting_row_with_focus(
                            ui,
                            theme,
                            &model::LABEL.to_string(),
                            Some(&model_desc),
                            |ui| {
                                let mut focused = false;
                                segal_cpui::view!(ui, theme, {
                                    <col class="w-full">
                                        {
                                            segal_cpui::view!(ui, theme, {
                                                <text class="w-full">{&file}</text>
                                            });
                                            let disabled = edit.is_none()
                                                || !dialogs.is_available()
                                                || dialogs.is_pending(&key)
                                                || self.writes.is_pending(FILE);
                                            let choose = ui
                                                .button(model::CHOOSE.to_string())
                                                .outline()
                                                .disabled(disabled)
                                                .aria_description(&button_desc)
                                                .response();
                                            land(ui, page, FILE, &choose, disabled);
                                            focused = choose.focused();
                                            if !disabled && choose.clicked() {
                                                let request = PickRequest::new(PickKind::File)
                                                    .title(model::CHOOSE.to_string())
                                                    .filter(FileFilter::new(model::LABEL.to_string(), &["vrm"]));
                                                if dialogs.request(key, request).is_err() {
                                                    self.picker_error = Some(path_picker::FILE_PICKER_UNAVAILABLE);
                                                }
                                            }
                                        }
                                    </col>
                                });
                                focused
                            },
                        );
                    });
                    if let Some(error) = self.picker_error {
                        segal_cpui::view!(ui, theme, {
                            <status_readout tone={ReadoutTone::Failed} message={&error.to_string()} />
                        });
                    }
                    said_under(ui, theme, None, self.writes.refusal(FILE));
                    let percent = config.read(keys::TALK_AI_AVATAR_SIZE);
                    let sizes = numbers(percent, [25, 40, 60], |v| {
                        tr!(size::VALUE, percent = v.to_string()).to_string()
                    });
                    for (id, label, desc, value, options) in [
                        (
                            rows::AVATAR_CORNER,
                            corner::LABEL,
                            corner::DESC,
                            config.read(keys::TALK_AI_AVATAR_CORNER),
                            vec![
                                ("bottom_right".into(), corner::BOTTOM_RIGHT.to_string()),
                                ("bottom_left".into(), corner::BOTTOM_LEFT.to_string()),
                            ],
                        ),
                        (
                            rows::AVATAR_SIZE,
                            size::LABEL,
                            size::DESC,
                            percent.to_string(),
                            sizes,
                        ),
                    ] {
                        if let Some(next) = choice_row(
                            ui,
                            theme,
                            page,
                            ChoiceRow {
                                blocked: None,
                                id,
                                label,
                                description: Some(desc),
                                value: &value,
                                options: &options,
                                disabled: edit.is_none() || self.writes.is_pending(id),
                                refusal: self.writes.refusal(id),
                            },
                        ) && let Some(link) = edit
                        {
                            let data = next
                                .parse::<i64>()
                                .map(Value::from)
                                .unwrap_or(Value::String(next));
                            let command = match id {
                                rows::AVATAR_CORNER => CoreCommand::SetTalkAiAvatarCorner(Option::<TalkAiAvatarCornerInput>::from_request(&data)),
                                rows::AVATAR_SIZE => CoreCommand::SetTalkAiAvatarSize(Option::<TalkAiAvatarSizeInput>::from_request(&data)),
                                _ => continue,
                            };
                            self.writes.send_command(link, id, command);
                        }
                    }
                }
            </setting_group>
        });
    }
}
