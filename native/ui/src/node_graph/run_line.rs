//! The line under the name of a workflow: the inputs and the outputs of the one that is on, as
//! small icons that have their color while they run and are gray while they do not (decided on
//! 2026-12-23). Words follow only for what needs the user. The sidebar and the panel inside VR
//! draw the same line.
use super::card_frame::draw_kind_icon_zoomed;
use super::catalog::{display_kind_name, kind_visual};
use super::*;
use crate::feature_switches::Feature;
use cpui::{Font, Painter};
use ng::sidebar as words;
use segal_cpui::ItemLine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PartState {
    Idle,
    Live,
    Failed,
}

/// An input or an output of the workflow, by the kind of the card that has the same icon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Part {
    pub kind: &'static str,
    pub state: PartState,
}

impl Part {
    /// One icon stands for every kind of file.
    fn name(&self) -> String {
        if self.kind == FILE { flow_text::STOP_FILES.to_string() } else { display_kind_name(self.kind) }
    }
}

const FILE: &str = "core.file.srt";

/// What needs the user, in a few words. The tooltip has the whole of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Alert {
    pub words: astarot_i18n::Key,
    pub failed: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct RunLine {
    pub parts: Vec<Part>,
    pub alert: Option<Alert>,
}

/// The size of an icon and the gap to the next one, for words of size 1. The gap gives way first.
const ICON: f32 = 1.25;
const GAP: f32 = 0.5;
const LEAST_GAP: f32 = 0.15;
/// The largest icon. As the mark of the row, it stops growing before the words do.
const LARGEST_ICON: f32 = 20.;
/// How strong an icon is while what it stands for does not run.
const IDLE: f32 = 0.45;
/// The room between the icons and the words after them.
const APART: f32 = 0.7;

/// The inputs, then the outputs. A file counts once, whatever is written.
fn parts(project: &Project, audience: &LiveAudienceSummary, failures: bool) -> Vec<Part> {
    const FILES: &[&str] = &["core.file.srt", "core.file.txt", "core.file.translated_srt", "core.file.wav"];
    let feature = |kind, feature, live| (kind, feature_kinds(feature), Some(feature), live);
    [
        feature("core.mic", Feature::MicInput, audience.mic_live),
        feature("core.speaker", Feature::Listening, audience.listening_live),
        feature("core.ocr", Feature::ChatReading, audience.ocr_live),
        ("core.talk_ai", &["core.talk_ai"], None, audience.talk_live),
        ("core.chatbox", &["core.chatbox"], None, audience.mic_chatbox_live || audience.manual_chat_live),
        feature("core.tts", Feature::Tts, audience.tts_live),
        feature("core.rvc", Feature::Rvc, audience.rvc_live),
        ("core.caption", &["core.caption"], None, audience.captions_live),
        (FILE, FILES, None, audience.recording_files.is_some()),
    ].into_iter().filter_map(|(kind, kinds, feature, live)| {
        let used = project.graph.nodes.iter()
            .any(|node| kinds.contains(&node.kind.as_str()) && project.graph.node_is_enabled_in_graph(&node.id));
        let failed = failures && audience.failed.iter().any(|(failed, _)| Some(*failed) == feature);
        let state = match (live, failed) {
            (true, _) => PartState::Live,
            (false, true) => PartState::Failed,
            (false, false) => PartState::Idle,
        };
        // What runs shows even where no node accounts for it, such as a microphone.
        (used || live).then_some(Part { kind, state })
    }).collect()
}

impl RunLine {
    /// `running` is the workflow that is on, where this is that one. `failures` is whether what
    /// failed at the last start still holds.
    pub(super) fn of(running: Option<&Project>, audience: &LiveAudienceSummary, failures: bool, alert: Option<Alert>) -> Self {
        Self { parts: running.map_or_else(Vec::new, |project| parts(project, audience, failures)), alert }
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.alert.is_none()
    }

    /// What the icons say, a line for each state.
    pub fn words(&self) -> Vec<String> {
        self.words_with(true)
    }

    /// [`Self::words`] without what does not run, unless nothing does.
    pub fn words_of_what_counts(&self) -> Vec<String> {
        self.words_with(self.parts.iter().all(|part| part.state == PartState::Idle))
    }

    fn words_with(&self, idle: bool) -> Vec<String> {
        let names = |state| {
            let names: Vec<_> = self.parts.iter().filter(|part| part.state == state).map(Part::name).collect();
            (!names.is_empty()).then(|| names.join(&flow_text::LIST_SEPARATOR.to_string()))
        };
        [
            names(PartState::Live).map(|list| tr!(words::PARTS_LIVE, list = list).to_string()),
            names(PartState::Failed).map(|list| tr!(words::PARTS_FAILED, list = list).to_string()),
            names(PartState::Idle).filter(|_| idle).map(|list| tr!(words::PARTS_IDLE, list = list).to_string()),
        ].into_iter().flatten().collect()
    }

    /// The parts that have room for their icon, in their order, where `slots` icons fit. What
    /// failed goes before what runs, and that before what does not.
    fn drawn(&self, slots: usize) -> Vec<Part> {
        let mut order: Vec<_> = (0..self.parts.len()).collect();
        order.sort_by_key(|&at| match self.parts[at].state {
            PartState::Failed => 0,
            PartState::Live => 1,
            PartState::Idle => 2,
        });
        order.truncate(slots);
        order.sort_unstable();
        order.into_iter().map(|at| self.parts[at]).collect()
    }
}

impl ItemLine for RunLine {
    /// The words are drawn whole while they fit, and the icons in the rest. Those without room are
    /// counted after the others.
    fn paint(&self, p: &mut Painter<'_>, theme: &SegalTheme, at: Rect, size: f32) {
        let c = theme.palette;
        let font = Font::ui(size);
        let words = self.alert.map(|alert| segal_cpui::middle_ellipsis(&alert.words.to_string(), at.w, |v| p.measure(font, v)));
        let words_width = words.as_ref().map_or(0., |words| p.measure(font, words));
        let room = at.w - if words.is_some() { words_width + APART * size } else { 0. };
        let side = (ICON * size).min(LARGEST_ICON).round();
        let least = side + (LEAST_GAP * size).round();
        // How many fit in `room`, side by side. The last one needs no gap after it.
        let fit = |room: f32| ((room + least - side) / least).max(0.) as usize;
        let all = self.parts.len();
        let more = |hidden: usize| format!("+{hidden}");
        let (drawn, step) = if fit(room) >= all {
            let widest = side + (GAP * size).round();
            let step = if all > 1 { ((room - side) / (all - 1) as f32).floor().min(widest) } else { widest };
            (self.parts.clone(), step)
        } else {
            (self.drawn(fit(room - p.measure(font, &more(all)) - LEAST_GAP * size)), least)
        };
        let mut end = at.x;
        for (part, x) in drawn.iter().zip((0..).map(|n| at.x + n as f32 * step)) {
            let (glyph, hue) = kind_visual(part.kind, theme);
            let color = match part.state {
                PartState::Live => hue,
                PartState::Idle => c.secondary_text.alpha(IDLE),
                PartState::Failed => c.state_failed,
            };
            draw_kind_icon_zoomed(p, glyph, (x + side / 2., at.y + at.h / 2.), side / 18., color);
            end = x + side;
        }
        // A count alone would not say of what.
        if !drawn.is_empty() && drawn.len() < all {
            let count = more(all - drawn.len());
            p.text(font, (end + least - side, at.y), &count, c.secondary_text);
            end += least - side + p.measure(font, &count);
        }
        if let (Some(words), Some(alert)) = (words, self.alert) {
            let x = if drawn.is_empty() { at.x } else { end + APART * size };
            p.text(font, (x, at.y), &words, if alert.failed { c.state_failed } else { c.secondary_text });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    fn states(line: &RunLine) -> Vec<(&'static str, PartState)> {
        line.parts.iter().map(|part| (part.kind, part.state)).collect()
    }

    /// A workflow with nodes of these kinds, all on.
    fn with(kinds: &[&str]) -> Project {
        let mut project = super::super::tests::sample_projects().default;
        let node = project.graph.nodes[0].clone();
        project.graph.nodes = kinds.iter().enumerate().map(|(at, kind)| {
            let mut node = node.clone();
            (node.id, node.kind) = (format!("n{at}"), (*kind).to_owned());
            node.settings.insert("enabled".into(), true.into());
            node
        }).collect();
        project
    }

    #[test]
    fn a_line_has_what_the_workflow_uses_and_whatever_runs() {
        use PartState::{Failed, Idle, Live};
        let _language = astarot_i18n::testing::use_language("ja");
        // Two voices, two files and what is neither an input nor an output.
        let mut project = with(&["core.file.txt", "core.caption", "core.tts.voicevox", "core.tts.irodori", "core.translate", "core.asr", "core.speaker", "core.file.wav", "core.chat", "core.rvc"]);
        project.graph.set_node_enabled("n9", false).unwrap();
        let line = |audience: &LiveAudienceSummary, failures| RunLine::of(Some(&project), audience, failures, None);
        let idle = [("core.speaker", Idle), ("core.tts", Idle), ("core.caption", Idle), ("core.file.srt", Idle)];
        let quiet = line(&LiveAudienceSummary { translation_live: true, ..Default::default() }, true);
        assert_eq!(states(&quiet), idle);
        assert_eq!(quiet.words(), ["止まっている: スピーカー聞き取り、テキスト読み上げ（TTS）、字幕オーバーレイ、ファイルへの保存"]);

        // A microphone that no node accounts for still shows.
        let some = LiveAudienceSummary {
            mic_live: true, captions_live: true, recording_files: Some(1),
            failed: vec![(Feature::Tts, "なし".into()), (Feature::Rvc, "なし".into())],
            ..Default::default()
        };
        let running = line(&some, true);
        assert_eq!(states(&running), [("core.mic", Live), ("core.speaker", Idle), ("core.tts", Failed), ("core.caption", Live), ("core.file.srt", Live)]);
        assert_eq!(running.words().len(), 3);
        // Why the last start failed is over after a stop, and what runs did not fail.
        assert_eq!(states(&line(&some, false))[2], ("core.tts", Idle));
        assert_eq!(states(&line(&LiveAudienceSummary { tts_live: true, ..some.clone() }, true))[2], ("core.tts", Live));

        let off = RunLine::of(None, &some, true, None);
        assert!(off.is_empty() && off.words().is_empty());
    }

    #[test]
    fn every_input_and_output_lights_its_own_icon() {
        let kinds = ["core.mic", "core.speaker", "core.ocr", "core.talk_ai", "core.chatbox", "core.tts", "core.rvc", "core.caption", "core.file.srt"];
        let project = with(&kinds);
        let none = LiveAudienceSummary::default;
        let cases = [
            LiveAudienceSummary { mic_live: true, ..none() },
            LiveAudienceSummary { listening_live: true, ..none() },
            LiveAudienceSummary { ocr_live: true, ..none() },
            LiveAudienceSummary { talk_live: true, ..none() },
            LiveAudienceSummary { mic_chatbox_live: true, ..none() },
            LiveAudienceSummary { tts_live: true, ..none() },
            LiveAudienceSummary { rvc_live: true, ..none() },
            LiveAudienceSummary { captions_live: true, ..none() },
            LiveAudienceSummary { recording_files: Some(1), ..none() },
        ];
        for (audience, kind) in cases.iter().zip(kinds) {
            let line = RunLine::of(Some(&project), audience, true, None);
            assert_eq!(line.parts.iter().map(|part| part.kind).collect::<Vec<_>>(), kinds);
            let live: Vec<_> = line.parts.iter().filter(|part| part.state == PartState::Live).map(|part| part.kind).collect();
            assert_eq!(live, [kind]);
        }
        let typed = RunLine::of(Some(&project), &LiveAudienceSummary { manual_chat_live: true, ..none() }, true, None);
        assert_eq!(typed.parts[4].state, PartState::Live);
        // Each has an icon of its own.
        let theme = SegalTheme::lilac();
        let icons: BTreeSet<_> = kinds.iter().map(|kind| format!("{:?}", kind_visual(kind, &theme).0)).collect();
        assert_eq!(icons.len(), kinds.len());
    }

    /// Where `line` is drawn in a room of this width, and the colors of what is drawn there.
    fn drawn(line: &RunLine, width: f32) -> (Vec<u32>, BTreeSet<u32>) {
        struct One(RunLine, f32);
        impl App for One {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let (line, width) = (&self.0, self.1);
                ui.canvas(400., 40.).paint(|p| line.paint(p, &SegalTheme::lilac(), Rect::new(20., 12., width, 16.), 12.));
            }
        }
        let mut target = Offscreen::new(400., 40., 1.).unwrap();
        let _ = Context::new(SegalTheme::lilac().to_cpui_theme()).frame(&mut target, &mut One(line.clone(), width));
        let shot = target.snapshot();
        let ground = shot.pixels[0];
        let ink = |x: u32| (0..shot.height).map(move |y| (y * shot.width + x) as usize).map(|at| shot.pixels[at]).filter(move |pixel| *pixel != ground);
        ((0..shot.width).filter(|&x| ink(x).next().is_some()).collect(), (0..shot.width).flat_map(ink).collect())
    }

    #[test]
    fn a_line_stays_in_its_room_and_its_words_go_before_its_icons() {
        for language in ["ja", "en"] {
            let _language = astarot_i18n::testing::use_language(language);
            let part = |kind, state| Part { kind, state };
            let parts = vec![
                part("core.mic", PartState::Idle), part("core.speaker", PartState::Idle), part("core.chatbox", PartState::Live),
                part("core.tts", PartState::Idle), part("core.rvc", PartState::Failed), part("core.caption", PartState::Live),
            ];
            let alert = Some(Alert { words: words::DIFFERENT_SHORT, failed: false });
            let (icons, both) = (RunLine { parts, alert: None }, RunLine { parts: Vec::new(), alert });
            let all = RunLine { parts: icons.parts.clone(), alert };
            let words_width = drawn(&both, 300.).0.len();
            for width in [12., 40., 70., 90., 110., 130., 160., 220., 300.] {
                for line in [&icons, &both, &all] {
                    let (columns, _) = drawn(line, width);
                    let (first, last) = (columns.first().copied().unwrap_or(20), columns.last().copied().unwrap_or(20));
                    assert!(first >= 19 && last as f32 <= 20. + width + 1., "{language} {width}: {first}..{last}");
                }
                // Its words are as wide beside the icons as alone, once they fit at all.
                if width > words_width as f32 + 4. {
                    let end = |line: &RunLine| drawn(line, width).0.last().copied().unwrap();
                    assert!(end(&all) - 20 >= words_width as u32 - 2, "{language} {width}");
                }
            }
            // Six icons of 15 pixels with 6 between them.
            assert!((118..=121).contains(&(drawn(&icons, 300.).0.last().unwrap() - 20)));
        }
    }

    #[test]
    fn with_little_room_what_runs_or_failed_keeps_its_icon() {
        let part = |kind, state| Part { kind, state };
        let line = RunLine {
            parts: vec![part("core.mic", PartState::Idle), part("core.speaker", PartState::Live), part("core.tts", PartState::Idle), part("core.rvc", PartState::Failed), part("core.caption", PartState::Live)],
            alert: None,
        };
        let kinds = |slots| line.drawn(slots).into_iter().map(|part| part.kind).collect::<Vec<_>>();
        assert_eq!(kinds(9), ["core.mic", "core.speaker", "core.tts", "core.rvc", "core.caption"]);
        assert_eq!(kinds(4), ["core.mic", "core.speaker", "core.rvc", "core.caption"]);
        assert_eq!(kinds(2), ["core.speaker", "core.rvc"]);
        assert_eq!(kinds(1), ["core.rvc"]);
        assert_eq!(kinds(0), [""; 0]);
    }
}
