//! What is live, beside the notifications in the bottom bar: a small icon for each input and output,
//! the one of its card, with the lit mark a running card has. The words are beside it on hover.
use super::card_frame::draw_kind_icon_zoomed;
use super::catalog::{kind_visual, outlet_words};
use super::*;
use cpui::{Font, accesskit::Role};
use segal_cpui::ItemMark;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Light {
    /// The kind of the card that has this icon.
    kind: &'static str,
    words: astarot_i18n::Key,
    mark: ItemMark,
}

/// The inputs and the outputs that are live, as the host measured them.
#[derive(Default)]
pub(super) struct Lights {
    inputs: Vec<Light>,
    outputs: Vec<Light>,
}

/// Paints the icon of the card `kind` around `center`, `icon` large, and at its corner a mark with
/// its turn. The control panel draws its icons in the same way.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_io_icon(p: &mut cpui::Painter<'_>, theme: &SegalTheme, kind: &str, center: (f32, f32), icon: f32, color: cpui::Color, mark: Option<(ItemMark, f32)>, ground: cpui::Color) {
    draw_kind_icon_zoomed(p, kind_visual(kind, theme).0, center, icon / 18., color);
    let Some((mark, turn)) = mark else { return };
    // On a round patch of the ground, as the mark of the folded sidebar.
    let (patch, size) = (icon * 0.3, icon * 0.4);
    let (x, y) = (center.0 + icon * 0.46, center.1 + icon * 0.42);
    p.rounded(Rect::new(x - patch, y - patch, 2. * patch, 2. * patch), patch, ground);
    segal_cpui::paint_item_mark(p, theme, mark, (x - size / 2., y - size / 2.), size, turn);
}

/// The line between the inputs and the outputs, with the room beside it.
const DIVIDER: f32 = 9.;

impl Lights {
    pub(super) fn of(live: &LiveAudienceSummary) -> Self {
        let lit = |on: bool, kind, words| on.then_some(Light { kind, words, mark: ItemMark::Running });
        let outlet = |on: bool, kind| outlet_words(kind).and_then(|words| lit(on, kind, words));
        let inputs = [
            lit(live.mic_live, "core.mic", ng::CAPTURING),
            lit(live.listening_live, "core.speaker", ng::lights::LISTENING),
            lit(live.ocr_live, "core.ocr", ng::lights::READING),
            lit(live.talk_live, "core.talk_ai", ng::lights::TALKING),
        ];
        // A voice that runs with no output known is no evidence that nobody hears it.
        let unknown = (live.tts_live || live.rvc_live) && !live.virtual_mic_live && !live.local_speaker_live;
        let outputs = [
            outlet(live.mic_chatbox_live || live.manual_chat_live, "core.chatbox"),
            outlet(live.virtual_mic_live, "core.output"),
            unknown.then_some(Light { kind: "core.output", words: ng::sidebar::UNCERTAIN, mark: ItemMark::Attention }),
            outlet(live.local_speaker_live, "core.speaker_output"),
            outlet(live.captions_live, "core.caption"),
            outlet(live.recording_files.is_some(), "core.file.srt"),
        ];
        Self { inputs: inputs.into_iter().flatten().collect(), outputs: outputs.into_iter().flatten().collect() }
    }

    fn cell(theme: &SegalTheme) -> f32 {
        sidebar::bar_icon_side(theme) + 10.
    }

    /// The room for every icon, or for none.
    pub(super) fn width(&self, theme: &SegalTheme) -> f32 {
        let count = self.inputs.len() + self.outputs.len();
        let divider = if self.inputs.is_empty() || self.outputs.is_empty() { 0. } else { DIVIDER };
        count as f32 * Self::cell(theme) + divider
    }

    /// What is live, in words: a line for the inputs and a line for the outputs.
    fn words(&self) -> Vec<String> {
        let list = |lights: &[Light]| lights.iter().map(|light| light.words.to_string()).collect::<Vec<_>>()
            .join(&flow_text::LIST_SEPARATOR.to_string());
        let mut lines = Vec::new();
        if !self.inputs.is_empty() {
            lines.push(tr!(ng::lights::INPUTS, list = list(&self.inputs)).to_string());
        }
        if !self.outputs.is_empty() {
            lines.push(tr!(ng::lights::OUTPUTS, list = list(&self.outputs)).to_string());
        }
        lines
    }

    /// Draws the icons in `room`. Those without room are counted at the end.
    pub(super) fn show(&self, ui: &mut Ui<'_>, theme: &SegalTheme, room: f32) {
        let cell = Self::cell(theme);
        let all: Vec<_> = self.inputs.iter().chain(&self.outputs).copied().collect();
        if all.is_empty() || room < cell {
            return;
        }
        let whole = self.width(theme) <= room;
        let slots = if whole { all.len() } else { (((room - DIVIDER) / cell).floor() as usize).clamp(1, all.len()) };
        let drawn = if whole { slots } else { slots - 1 };
        // The line stands after the last input while an output follows it.
        let split = (!self.inputs.is_empty() && self.inputs.len() < drawn).then_some(self.inputs.len());
        let width = slots as f32 * cell + if split.is_some() { DIVIDER } else { 0. };
        let (height, icon) = (ui.theme().control_height, sidebar::bar_icon_side(theme));
        let lines = self.words();
        let colors = *theme;
        let response = ui.canvas(width, height)
            .aria_role(Role::Status)
            .aria_label(lines.join(" "))
            .paint(move |p| {
                for (at, light) in all.iter().take(drawn).enumerate() {
                    let left = at as f32 * cell + if split.is_some_and(|split| at >= split) { DIVIDER } else { 0. };
                    if split == Some(at) {
                        p.rect(Rect::new(left - DIVIDER / 2., (height - icon) / 2., 1., icon), colors.palette.border);
                    }
                    let color = kind_visual(light.kind, &colors).1;
                    let center = (left + cell / 2., height / 2.);
                    paint_io_icon(p, &colors, light.kind, center, icon, color, Some((light.mark, 0.)), colors.palette.rail);
                }
                if drawn < all.len() {
                    let (font, more) = (Font::ui(icon * 0.65), format!("+{}", all.len() - drawn));
                    let left = drawn as f32 * cell + if split.is_some() { DIVIDER } else { 0. };
                    let x = left + (cell - p.measure(font, &more)) / 2.;
                    p.text(font, (x, height / 2. - icon * 0.45), &more, colors.palette.secondary_text);
                }
            });
        ui.tooltip_with(&response, lines.join("\n")).side(Side::Top);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(lights: &[Light]) -> Vec<&'static str> {
        lights.iter().map(|light| light.kind).collect()
    }

    #[test]
    fn a_light_is_lit_only_for_what_is_live() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let quiet = Lights::of(&LiveAudienceSummary { translation_live: true, ..Default::default() });
        assert_eq!((quiet.width(&SegalTheme::lilac()), quiet.words()), (0., Vec::new()));

        let all = Lights::of(&LiveAudienceSummary {
            mic_live: true,
            listening_live: true,
            ocr_live: true,
            talk_live: true,
            mic_chatbox_live: true,
            manual_chat_live: true,
            virtual_mic_live: true,
            local_speaker_live: true,
            tts_live: true,
            captions_live: true,
            recording_files: Some(2),
            ..Default::default()
        });
        assert_eq!(kinds(&all.inputs), ["core.mic", "core.speaker", "core.ocr", "core.talk_ai"]);
        assert_eq!(kinds(&all.outputs), ["core.chatbox", "core.output", "core.speaker_output", "core.caption", "core.file.srt"]);
        assert!(all.inputs.iter().chain(&all.outputs).all(|light| light.mark == ItemMark::Running));
        // Each has an icon of its own, not the one of an unknown kind.
        let theme = SegalTheme::lilac();
        let icons: std::collections::BTreeSet<_> = all.inputs.iter().chain(&all.outputs)
            .map(|light| format!("{:?}", kind_visual(light.kind, &theme).0)).collect();
        assert_eq!(icons.len(), 9);
        assert!(!icons.contains(&format!("{:?}", kind_visual("plugin", &theme).0)));
        assert_eq!(all.words()[0], "入力: 収音中、相手の声を聞き取り中、チャットを読み取り中、おしゃべりAIと会話中");
    }

    #[test]
    fn a_voice_with_no_known_output_asks_for_attention() {
        for (tts_live, rvc_live) in [(true, false), (false, true)] {
            let live = LiveAudienceSummary { tts_live, rvc_live, ..Default::default() };
            let lights = Lights::of(&live);
            assert_eq!(lights.outputs, [Light { kind: "core.output", words: ng::sidebar::UNCERTAIN, mark: ItemMark::Attention }]);
            let known = Lights::of(&LiveAudienceSummary { local_speaker_live: true, ..live });
            assert_eq!(kinds(&known.outputs), ["core.speaker_output"]);
            assert_eq!(known.outputs[0].mark, ItemMark::Running);
        }
    }
}
