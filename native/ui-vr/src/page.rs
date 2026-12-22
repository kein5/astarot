//! The log, wrist launcher and toolbar share one texture. The overlay crops each
//! region and translates laser input back into the same atlas coordinates.
use astarot_i18n::keys::vr_panel as text;
use astarot_vr_overlay::layout::{PANEL_TITLE_BAR_PX, VrLayout};
use cpui::{App, Place, Ui};
use segal_cpui::SegalTheme;

pub struct VrPage {
    pub layout: VrLayout,
    pub open: bool,
    pub recall: bool,
    pub stop_all: bool,
    project: String,
    file_progress: Option<String>,
    file_warning: Option<String>,
    pub audience: String,
    pub manual_chat_live: bool,
    pub active_count: Option<usize>,
    pub state_read: Option<std::time::Instant>,
    theme: SegalTheme,
    caption: String,
    language: &'static str,
}

impl VrPage {
    pub fn new(
        layout: VrLayout,
        theme: SegalTheme,
        caption: String,
        language: &'static str,
    ) -> Self {
        Self {
            layout,
            open: false,
            recall: false,
            stop_all: false,
            project: String::new(),
            file_progress: None,
            file_warning: None,
            audience: String::new(),
            manual_chat_live: false,
            active_count: None,
            state_read: None,
            theme,
            caption,
            language,
        }
    }

    pub fn update_notices(&mut self, project: String, progress: Option<String>, warning: Option<String>) -> bool {
        let changed = self.project != project || self.file_progress != progress || self.file_warning != warning;
        self.project = project;
        self.file_progress = progress;
        self.file_warning = warning;
        changed
    }

    pub fn update(&mut self, layout: VrLayout, caption: String, language: &'static str) -> bool {
        let changed = self.layout != layout || self.caption != caption || self.language != language;
        self.layout = layout;
        self.caption = caption;
        self.language = language;
        changed
    }
}

impl App for VrPage {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let palette = self.theme.palette;
        // The background extends into both opacity swatches beside the log.
        ui.column().fill().bg(palette.canvas).children(|_| {});
        let (x, y, w, h) = self.layout.panel;
        ui.overlay(Place::At(x as f32, y as f32))
            .w(w as f32)
            .h(h as f32)
            .children(|ui| {
                ui.row()
                    .w_fill()
                    .h(PANEL_TITLE_BAR_PX as f32)
                    .bg(palette.rail)
                    .px(24.)
                    .items_center()
                    .children(|ui| {
                        ui.text(text::WINDOW_LOG).text_size(24.).text_color(palette.text);
                        segal_cpui::identifier_label(ui,"project",&self.project,cpui::Font::ui(20.),palette.text);
                        let mut theme = ui.theme();
                        theme.control_height = PANEL_TITLE_BAR_PX as f32;
                        let response = ui.key("stop-all", |ui| {
                            ui.with_theme(theme, |ui| ui.button(astarot_i18n::keys::io_flow::STOP_ALL).outline().response())
                        });
                        if response.clicked() {
                            self.stop_all = true;
                        }
                    });
                if !self.audience.is_empty() {
                    ui.text(&self.audience).w_fill().text_size(20.).text_color(palette.text);
                }
                for line in self.file_progress.iter().chain(&self.file_warning) {
                    ui.text(line).w_fill().text_size(20.).text_color(palette.text);
                }
                ui.scroll().fill().p(24.).children(|ui| {
                    ui.text(&self.caption)
                        .w_fill()
                        .text_size(24.)
                        .text_color(palette.text);
                });
            });
        // Place::At flips near a window edge. The overlay samples fixed atlas
        // coordinates for both the wrist launcher and the toolbar.
        let (x, y, w, h) = self.layout.launcher;
        ui.column().absolute().left(x as f32).top(y as f32)
            .w(w as f32)
            .h(h as f32)
            .bg(palette.rail)
            .children(|ui| {
                ui.row()
                    .fill()
                    .items_center()
                    .gap(24.)
                    .px(32.)
                    .children(|ui| {
                        let log = ui.button(text::WINDOW_LOG).large().w(380.);
                        let log = if self.open {
                            log.primary()
                        } else {
                            log.outline()
                        };
                        if log.clicked() {
                            self.open = !self.open;
                        }
                        if ui
                            .button(text::RECALL_LOG)
                            .large()
                            .w(380.)
                            .disabled(!self.open)
                            .clicked()
                        {
                            self.recall = true;
                        }
                    });
            });
        let (x, y, w, h) = self.layout.toolbar;
        ui.column().absolute().left(x as f32).top(y as f32)
            .w(w as f32)
            .h(h as f32)
            .bg(palette.rail)
            .children(|ui| {
                ui.row().fill().items_center().px(24.).children(|ui| {
                    if ui.button(text::RECALL_LOG).large().w_fill().clicked() {
                        self.recall = true;
                    }
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VrPanelHost;
    use astarot_vr_overlay::surface::{PageHandoff, PanelSurface, PointerInput};
    use std::sync::Arc;

    #[test]
    fn save_progress_redraws_while_stop_all_failure_and_gap_stay_visible() {
        use astarot_i18n::keys::io_flow as words;
        let mut page = VrPage::new(VrLayout::for_panel(960, 560), SegalTheme::dark_studio(), String::new(), "en");
        let stop = words::STOP_FAILED.to_string();
        let gap = Some(words::FILE_INCOMPLETE.to_string());
        for message in [
            astarot_i18n::tr!(words::FILE_FINISHING, n = 2).to_string(),
            astarot_i18n::tr!(words::FILE_FINISHED, n = 2).to_string(),
        ] {
            let progress = Some(message);
            assert!(page.update_notices(stop.clone(), progress.clone(), gap.clone()));
            assert_eq!(page.project, stop);
            assert_eq!(page.file_progress, progress);
            assert_eq!(page.file_warning, gap);
            assert!(!page.update_notices(stop.clone(), progress, gap.clone()));
        }
    }

    #[test]
    fn launcher_and_toolbar_receive_clicks_in_their_atlas_regions() {
        let layout = VrLayout::default_layout();
        let theme = SegalTheme::dark_studio();
        let page = VrPage::new(layout, theme, String::new(), "en");
        let surface = Arc::new(PageHandoff::default());
        let mut host =
            VrPanelHost::attach(surface.clone(), page, theme, &Default::default(), layout.atlas.0, layout.atlas.1).unwrap();
        let id = host.instance_id();
        for (left, top, _, height) in [layout.launcher, layout.toolbar] {
            let (x, y) = (i64::from(left + 120), i64::from(top + height / 2));
            surface.pointer(id, PointerInput::Down { x, y });
            surface.pointer(id, PointerInput::Up { x, y });
            host.pump_and_render().unwrap();
            assert!(host.app().open);
            assert_eq!(host.app().recall, left == layout.toolbar.0);
        }
    }
}
