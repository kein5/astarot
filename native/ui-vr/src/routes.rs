//! Representative VR panel screen: Routes window (`VrRoutesPanel`).
//!
//! Mirrors the structure and product invariants of `src-ui/views/vr/VrRoutesWindow.tsx`:
//! - Minimum typography size is 16 logical px (`DESIGN.md` VR panel typography scale).
//! - "すべて停止" (Stop all) is the first, widest action and is never locked even when desktop
//!   settings lock other route switches (`PRODUCT.md`).
//! - TTS and RVC switches and 3-step volumes (`50 / 100 / 200%`) remain independently controllable.

use astarot_i18n::keys::cpui::vr_routes as text;
use astarot_i18n::{Key, tr};
use cpui::{App, Appearance, FontWeight, Rect, Ui};
use segal_cpui::{DangerButton, ReadoutTone, SegalTheme, danger_button, status_readout};

/// Route presets matching `src-ui/views/vr/VrRoutesWindow.tsx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VrRoutePreset {
    Conversation,
    CaptionsOnly,
    SpeechOnly,
    VoiceChanger,
}

impl VrRoutePreset {
    pub const ALL: [Self; 4] = [
        Self::Conversation,
        Self::CaptionsOnly,
        Self::SpeechOnly,
        Self::VoiceChanger,
    ];

    /// The preset's name, in the language of the UI.
    pub const fn label(self) -> Key {
        match self {
            Self::Conversation => text::PRESET_CONVERSATION,
            Self::CaptionsOnly => text::PRESET_CAPTIONS_ONLY,
            Self::SpeechOnly => text::PRESET_SPEECH_ONLY,
            Self::VoiceChanger => text::PRESET_VOICE_CHANGER,
        }
    }
}

/// Interactive state for the representative VR Routes panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VrRoutesState {
    pub send_mic_chat: bool,
    pub send_mic_translate: bool,
    pub send_mic_tts: bool,
    pub send_mic_rvc: bool,
    pub recv_voice_caption: bool,
    pub recv_voice_translate: bool,
    pub tts_volume_percent: i64,
    pub rvc_volume_percent: i64,
    pub active_preset: Option<VrRoutePreset>,
    pub locked_by_desktop_settings: bool,
    pub stop_all_count: u32,
}

impl Default for VrRoutesState {
    fn default() -> Self {
        Self {
            send_mic_chat: true,
            send_mic_translate: true,
            send_mic_tts: false,
            send_mic_rvc: false,
            recv_voice_caption: true,
            recv_voice_translate: true,
            tts_volume_percent: 100,
            rvc_volume_percent: 100,
            active_preset: Some(VrRoutePreset::Conversation),
            locked_by_desktop_settings: false,
            stop_all_count: 0,
        }
    }
}

impl VrRoutesState {
    /// Returns `true` while any send or receive route switch is active.
    pub const fn running(&self) -> bool {
        self.send_mic_chat
            || self.send_mic_translate
            || self.send_mic_tts
            || self.send_mic_rvc
            || self.recv_voice_caption
            || self.recv_voice_translate
    }

    /// Stops every active route immediately. Never locked even when desktop settings are open.
    pub fn stop_all(&mut self) {
        self.send_mic_chat = false;
        self.send_mic_translate = false;
        self.send_mic_tts = false;
        self.send_mic_rvc = false;
        self.recv_voice_caption = false;
        self.recv_voice_translate = false;
        self.active_preset = None;
        self.stop_all_count += 1;
    }

    /// Applies a route preset (ignored while `locked_by_desktop_settings` is `true`).
    pub fn apply_preset(&mut self, preset: VrRoutePreset) {
        if self.locked_by_desktop_settings {
            return;
        }
        self.active_preset = Some(preset);
        match preset {
            VrRoutePreset::Conversation => {
                self.send_mic_chat = true;
                self.send_mic_translate = true;
                self.send_mic_tts = false;
                self.send_mic_rvc = false;
                self.recv_voice_caption = true;
                self.recv_voice_translate = true;
            }
            VrRoutePreset::CaptionsOnly => {
                self.send_mic_chat = false;
                self.send_mic_translate = false;
                self.send_mic_tts = false;
                self.send_mic_rvc = false;
                self.recv_voice_caption = true;
                self.recv_voice_translate = true;
            }
            VrRoutePreset::SpeechOnly => {
                self.send_mic_chat = true;
                self.send_mic_translate = false;
                self.send_mic_tts = true;
                self.send_mic_rvc = false;
                self.recv_voice_caption = false;
                self.recv_voice_translate = false;
            }
            VrRoutePreset::VoiceChanger => {
                self.send_mic_chat = false;
                self.send_mic_translate = false;
                self.send_mic_tts = false;
                self.send_mic_rvc = true;
                self.recv_voice_caption = false;
                self.recv_voice_translate = false;
            }
        }
    }
}

/// CPUI VR Routes panel view rendered into `cpui::Offscreen` for OpenVR transfer.
pub struct VrRoutesPanel {
    theme: SegalTheme,
    state: VrRoutesState,
    appearance_initialized: bool,
    stop_button_rect: Rect,
}

impl VrRoutesPanel {
    /// Creates a VR Routes panel using ASTAROT's Dark Studio tokens scaled for VR readability
    /// (minimum body text >= 16 logical px per `DESIGN.md`).
    pub fn new(state: VrRoutesState) -> Self {
        let theme = SegalTheme::dark_studio()
            .with_ui_scaling(115)
            .with_reduced_motion(true);
        Self {
            theme,
            state,
            appearance_initialized: false,
            stop_button_rect: Rect::default(),
        }
    }

    pub fn state(&self) -> &VrRoutesState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut VrRoutesState {
        &mut self.state
    }

    pub fn theme(&self) -> &SegalTheme {
        &self.theme
    }

    /// Returns the laid-out rectangle of the "すべて停止" button (used by laser-click tests).
    pub fn stop_button_rect(&self) -> Rect {
        self.stop_button_rect
    }
}

impl App for VrRoutesPanel {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if !self.appearance_initialized {
            self.appearance_initialized = true;
            let cpui_theme = self.theme.to_cpui_theme();
            ui.set_themes(cpui_theme, cpui_theme);
            ui.set_appearance(Appearance::Dark);
        }

        let theme = self.theme;
        let locked = self.state.locked_by_desktop_settings;
        let mut clicked_stop_all = false;
        let mut clicked_preset: Option<VrRoutePreset> = None;
        let mut clicked_tts_vol: Option<i64> = None;
        let mut clicked_rvc_vol: Option<i64> = None;
        let mut stop_rect = Rect::default();

        ui.column()
            .fill()
            .p(16.0)
            .gap(12.0)
            .bg(theme.palette.canvas)
            .children(|ui| {
                // Window title row (VR min 16px body / 22px heading)
                ui.row().w_fill().items_center().gap(12.0).children(|ui| {
                    ui.text(tr!(text::TITLE))
                        .text_size(22.0)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.palette.text);
                    ui.text(if self.state.running() {
                        text::RUNNING
                    } else {
                        text::ALL_OFF
                    })
                    .text_size(16.0)
                    .text_color(if self.state.running() {
                        theme.palette.primary
                    } else {
                        theme.palette.description_text
                    });
                });

                // Top bar: Stop all (never locked) + Presets
                ui.row().w_fill().flex_wrap().gap(10.0).items_center().children(|ui| {
                    let (_, stop_wrap) = ui.row().children_with_response(|ui| {
                        // With nothing running it is drawn at half strength, as in the Tauri app's
                        // window, and still answers a press: stop all is never locked.
                        let idle = !self.state.running();
                        if danger_button(ui, &theme, tr!(text::STOP_ALL), DangerButton { idle, ..DangerButton::default() }).clicked() {
                            clicked_stop_all = true;
                        }
                    });
                    stop_rect = stop_wrap.rect();
                    for preset in VrRoutePreset::ALL {
                        let btn = ui.button(preset.label());
                        let btn = if self.state.active_preset == Some(preset) {
                            btn.primary()
                        } else {
                            btn
                        };
                        let resp = if locked { btn.disabled(true) } else { btn };
                        if resp.clicked() {
                            clicked_preset = Some(preset);
                        }
                    }
                });

                if locked {
                    status_readout(
                        ui,
                        &theme,
                        ReadoutTone::Warning,
                        &tr!(text::LOCKED).to_string(),
                    );
                }

                // Two-column Send / Receive routes
                ui.row().fill().gap(12.0).children(|ui| {
                    // Send column
                    ui.column()
                        .fill()
                        .p(12.0)
                        .gap(10.0)
                        .bg(theme.palette.surface)
                        .border(1.0, theme.palette.border)
                        .rounded(theme.radii.group)
                        .children(|ui| {
                            ui.text(tr!(text::SEND))
                                .text_size(18.0)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.palette.text);
                            ui.switch(&mut self.state.send_mic_chat, tr!(text::SEND_CHATBOX))
                                .disabled(locked);
                            ui.switch(&mut self.state.send_mic_translate, tr!(text::SEND_TRANSLATE))
                                .disabled(locked);
                            ui.switch(&mut self.state.send_mic_tts, tr!(text::SEND_TTS))
                                .disabled(locked);
                            ui.switch(&mut self.state.send_mic_rvc, tr!(text::SEND_RVC))
                                .disabled(locked);
                        });

                    // Receive column + TTS/RVC independent volumes
                    ui.column()
                        .fill()
                        .p(12.0)
                        .gap(10.0)
                        .bg(theme.palette.surface)
                        .border(1.0, theme.palette.border)
                        .rounded(theme.radii.group)
                        .children(|ui| {
                            ui.text(tr!(text::RECEIVE))
                                .text_size(18.0)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.palette.text);
                            ui.switch(&mut self.state.recv_voice_caption, tr!(text::RECEIVE_CAPTION))
                                .disabled(locked);
                            ui.switch(&mut self.state.recv_voice_translate, tr!(text::RECEIVE_TRANSLATE))
                                .disabled(locked);

                            ui.text(tr!(
                                text::VOLUMES,
                                tts = self.state.tts_volume_percent,
                                rvc = self.state.rvc_volume_percent,
                            ))
                            .text_size(16.0)
                            .text_color(theme.palette.secondary_text);

                            // i18n-exempt-start: TTS and RVC with a number, the same in every language
                            ui.row().gap(8.0).children(|ui| {
                                for vol in [50_i64, 100, 200] {
                                    let b = ui.button(format!("TTS {vol}%")).small().disabled(locked);
                                    let b = if self.state.tts_volume_percent == vol {
                                        b.primary()
                                    } else {
                                        b
                                    };
                                    if b.clicked() {
                                        clicked_tts_vol = Some(vol);
                                    }
                                }
                            });
                            ui.row().gap(8.0).children(|ui| {
                                for vol in [50_i64, 100, 200] {
                                    let b = ui.button(format!("RVC {vol}%")).small().disabled(locked);
                                    let b = if self.state.rvc_volume_percent == vol {
                                        b.primary()
                                    } else {
                                        b
                                    };
                                    if b.clicked() {
                                        clicked_rvc_vol = Some(vol);
                                    }
                                }
                            });
                            // i18n-exempt-end
                        });
                });

                let on_or_off = |on: bool| if on { text::STATE_ON } else { text::STATE_OFF };
                let summary = tr!(
                    text::SUMMARY,
                    stops = self.state.stop_all_count,
                    tts = on_or_off(self.state.send_mic_tts).to_string(),
                    rvc = on_or_off(self.state.send_mic_rvc).to_string(),
                )
                .to_string();
                status_readout(
                    ui,
                    &theme,
                    if self.state.running() {
                        ReadoutTone::Active
                    } else {
                        ReadoutTone::Info
                    },
                    &summary,
                );
            });

        self.stop_button_rect = stop_rect;

        if clicked_stop_all {
            self.state.stop_all();
        }
        if let Some(preset) = clicked_preset {
            self.state.apply_preset(preset);
        }
        if !self.state.locked_by_desktop_settings {
            if let Some(vol) = clicked_tts_vol {
                self.state.tts_volume_percent = vol;
            }
            if let Some(vol) = clicked_rvc_vol {
                self.state.rvc_volume_percent = vol;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{DEFAULT_VR_PANEL_SIZE, VrPanelHost};
    use astarot_vr_overlay::surface::{PageHandoff, PanelSurface, PointerInput};
    use segal_cpui::FontConfig;
    use std::sync::Arc;

    /// Every text of the panel, as a screen reader gets it.
    fn panel_texts(state: VrRoutesState) -> Vec<String> {
        let mut panel = VrRoutesPanel::new(state);
        let font_set = FontConfig::default().to_cpui_font_set();
        let mut target = cpui::Offscreen::with_fonts(1024.0, 768.0, 1.0, &font_set).expect("offscreen");
        let mut ctx = cpui::Context::new(panel.theme().to_cpui_theme());
        let _ = ctx.frame(&mut target, &mut panel);
        let _ = ctx.frame(&mut target, &mut panel);
        ctx.accessibility()
            .nodes
            .iter()
            .flat_map(|(_, node)| [node.label(), node.value()])
            .flatten()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn panel_text_follows_the_ui_language() {
        let state = VrRoutesState {
            send_mic_tts: true,
            locked_by_desktop_settings: true,
            ..Default::default()
        };
        let japanese = [
            "経路（VR パネル）",
            "動作中",
            "すべて停止",
            "会話",
            "字幕のみ",
            "読み上げのみ",
            "声質変換",
            "デスクトップ側の設定画面が開いているため切替ロック中（「すべて停止」のみ有効）",
            "送信（自分の声）",
            "チャットボックスへ送信",
            "送信前に翻訳",
            "読み上げ（TTS）",
            "声質変換（RVC）",
            "受信（相手の声）",
            "字幕を表示",
            "受信を翻訳",
            "TTS 音量: 100% / RVC 音量: 100%",
            "TTS 50%",
            "RVC 200%",
            "CPUI Offscreen → PanelSurface | 停止回数: 0 | TTS: ON / RVC: OFF",
        ];
        let english = [
            "Routes (VR panel)",
            "Running",
            "Stop all",
            "Conversation",
            "Captions only",
            "Read aloud only",
            "Voice changer",
            "The switches are locked while the settings are open on the desktop. Only Stop all works.",
            "Send (your voice)",
            "Send to chatbox",
            "Translate before sending",
            "Read aloud (TTS)",
            "Voice changer (RVC)",
            "Receive (others' voice)",
            "Show captions",
            "Translate what you receive",
            "TTS volume: 100% / RVC volume: 100%",
            "TTS 50%",
            "RVC 200%",
            "CPUI Offscreen → PanelSurface | Stops: 0 | TTS: ON / RVC: OFF",
        ];
        for (language, expected) in [("ja", japanese), ("en", english)] {
            let _language = astarot_i18n::testing::use_language(language);
            let texts = panel_texts(state.clone());
            for words in expected {
                assert!(texts.iter().any(|text| text == words), "{language}: {words} in {texts:?}");
            }
            let mut stopped = state.clone();
            stopped.stop_all();
            let all_off = if language == "ja" { "すべてオフ" } else { "All off" };
            assert!(panel_texts(stopped).iter().any(|text| text == all_off), "{language}: {all_off}");
        }
    }

    // CT-24 (docs/spec/contracts.md): the panel is drawn for the headset, and its All off is pressed.
    #[test]
    fn vr_routes_panel_renders_to_panel_surface_resizes_and_handles_stop_all_click() {
        let _language = astarot_i18n::testing::use_language("ja");
        let handoff = Arc::new(PageHandoff::default());
        let initial_state = VrRoutesState {
            send_mic_tts: true,
            send_mic_rvc: true,
            // Stop all must still work even when desktop settings lock route switches.
            locked_by_desktop_settings: true,
            ..Default::default()
        };

        let panel = VrRoutesPanel::new(initial_state);
        let theme = *panel.theme();
        let mut host = VrPanelHost::attach(
            Arc::clone(&handoff),
            panel,
            theme,
            &FontConfig::default(),
            DEFAULT_VR_PANEL_SIZE.0,
            DEFAULT_VR_PANEL_SIZE.1,
        )
        .expect("attach VR panel host");

        let id = host.instance_id();
        assert_eq!(handoff.find(), Some(id));
        let first_frame = handoff.capture(id).expect("initial BGRA frame published");
        assert_eq!(first_frame.width, DEFAULT_VR_PANEL_SIZE.0);
        assert_eq!(first_frame.height, DEFAULT_VR_PANEL_SIZE.1);
        assert_eq!(
            first_frame.bgra.len(),
            (DEFAULT_VR_PANEL_SIZE.0 * DEFAULT_VR_PANEL_SIZE.1 * 4) as usize
        );
        // Verify Dark Studio canvas and rendered content (not blank / uniform).
        assert!(
            first_frame
                .bgra
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| px.as_slice() != &first_frame.bgra[..4]),
            "rendered VR panel frame must contain visible widgets"
        );

        // Second render pass settles laid-out button coordinates for pointer hit-testing.
        host.render_and_publish();
        let stop_rect = host.app().stop_button_rect();
        assert!(
            stop_rect.w > 20.0 && stop_rect.h > 16.0,
            "stop_all button rect should be laid out: {stop_rect:?}"
        );

        // Resize through PanelSurface trait and verify updated frame dimensions.
        assert_eq!(handoff.resize(id, 1024, 600), (1024, 600));
        assert!(host.pump_and_render().expect("pump resize"));
        let resized = handoff.capture(id).expect("resized frame");
        assert_eq!((resized.width, resized.height), (1024, 600));

        // Re-read stop button rect after resize and click it via PanelSurface::pointer.
        host.render_and_publish();
        let stop_rect = host.app().stop_button_rect();
        // CPUI blends text in linear light. Subtract the surface before comparing opacity.
        let linear = |byte: u8| {
            let v = f32::from(byte) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        let surface = theme.palette.surface;
        let background = linear((surface.r * 255.0).round() as u8) - linear((surface.b * 255.0).round() as u8);
        let reddest = |handoff: &PageHandoff| {
            let frame = handoff.capture(id).expect("frame");
            let (x0, y0) = (stop_rect.x.ceil() as u32 + 4, stop_rect.y.ceil() as u32 + 4);
            let (x1, y1) = ((stop_rect.x + stop_rect.w) as u32 - 4, (stop_rect.y + stop_rect.h) as u32 - 4);
            (y0..y1)
                .flat_map(|y| (x0..x1).map(move |x| ((y * frame.width + x) * 4) as usize))
                .map(|at| linear(frame.bgra[at + 2]) - linear(frame.bgra[at]) - background)
                .reduce(f32::max)
                .expect("the stop's words")
        };
        let running = reddest(&handoff);
        assert!(running > 0.1, "stop all is red words while routes run ({running})");
        let press = |handoff: &PageHandoff, host: &mut VrPanelHost<VrRoutesPanel>| {
            let cx = (stop_rect.x + stop_rect.w * 0.5) as i64;
            let cy = (stop_rect.y + stop_rect.h * 0.5) as i64;
            handoff.pointer(id, PointerInput::Down { x: cx, y: cy });
            handoff.pointer(id, PointerInput::Up { x: cx, y: cy });
            assert!(host.pump_and_render().expect("pump click"));
            // One extra render publishes the post-click visual state.
            host.render_and_publish();
        };
        press(&handoff, &mut host);

        assert!(!host.app().state().running(), "Stop all must disable every route even when locked");
        assert_eq!(host.app().state().stop_all_count, 1);
        // With nothing running it is drawn at half strength, and it still answers a press.
        let idle = reddest(&handoff);
        assert!((0.4..=0.6).contains(&(idle / running)), "stop all at half strength ({idle}, {running} while running)");
        press(&handoff, &mut host);
        assert_eq!(host.app().state().stop_all_count, 2);

        // Dropping the host detaches from PageHandoff and clears the captured picture.
        drop(host);
        assert_eq!(handoff.find(), None);
        assert_eq!(handoff.capture(id), None);
    }

    #[test]
    fn tts_and_rvc_remain_independent_switches_and_presets_respect_lock() {
        let mut state = VrRoutesState::default();
        state.apply_preset(VrRoutePreset::SpeechOnly);
        assert!(state.send_mic_tts);
        assert!(!state.send_mic_rvc);

        state.apply_preset(VrRoutePreset::VoiceChanger);
        assert!(!state.send_mic_tts);
        assert!(state.send_mic_rvc);

        state.locked_by_desktop_settings = true;
        state.apply_preset(VrRoutePreset::Conversation);
        assert_eq!(state.active_preset, Some(VrRoutePreset::VoiceChanger));

        state.stop_all();
        assert!(!state.running());
        assert_eq!(state.stop_all_count, 1);
    }
}
