//! Why a node that is on does nothing while its workflow runs, and where that is changed.
//!
//! The switch of a card says what the workflow uses. Each feature has a switch of its own in the
//! control panel, and the settings decide whether captions show and whether anything is sent, so a
//! node can be on and still do nothing. Its card says which of these it is.

use super::search::NodeMeta;
use super::*;
use crate::feature_switches::{Block, Feature};
use crate::settings_frame::SettingEntry;
use astarot_core::controller::messages::plan::free_graph::{FreeGraph, GraphNode, ports_for_node};
#[cfg(test)]
use astarot_core::controller::messages::plan::free_graph::ports_for_kind;
use inspector::InspectorAction;
use ng::idle as words;

/// Why a card stands still. What is missing has the card's `attention` too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Idle {
    /// For the foot of the card.
    pub short: String,
    /// What makes it run.
    pub detail: String,
}

/// What `block` misses, in the few words that the foot of a card has room for.
fn short(block: &Block) -> astarot_i18n::Key {
    match block.reason.as_str() {
        "asr_engine" => words::ENGINE,
        "translation_model" | "asr_models" | "asr_external_model" | "ocr_models" | "tts_model" | "rvc_model" => words::MODEL,
        "translation_downloading" => words::DOWNLOADING,
        "asr_endpoint" | "tts_output_device" | "rvc_output_device" => ng::stage2::SUMMARY_DEVICE_UNSET,
        "tts_engine_voice" => ng::stage2::SUMMARY_VOICE_UNSET,
        _ => words::SETUP,
    }
}

/// The place that helps with what `block` misses.
fn way_out(block: &Block, feature: Feature) -> InspectorAction {
    match block.reason.as_str() {
        "resource_budget" => InspectorAction::OpenResources,
        "asr_engine" => InspectorAction::OpenSetting("transcription.engine"),
        "asr_models" => InspectorAction::OpenSetting("transcription.downloads"),
        "translation_model" => InspectorAction::OpenSetting("translation.downloads"),
        _ => InspectorAction::OpenCommonSettingsPage(block.page(feature)),
    }
}

/// What the button that leads to `way` says.
pub(super) fn way_label(way: &InspectorAction) -> Option<String> {
    let open = |page: PageId| Some(tr!(ng::SETUP_OPEN_PAGE, page = page.label().to_string()).to_string());
    match way {
        InspectorAction::OpenResources => Some(ng::band::OPEN_RESOURCES.to_string()),
        InspectorAction::OpenControlPanel => Some(astarot_i18n::keys::cpui::first_run::OPEN_CONTROL_PANEL.to_string()),
        InspectorAction::OpenFiles => Some(words::FILES_OPEN.to_string()),
        InspectorAction::OpenCommonSettingsPage(page) => open(*page),
        InspectorAction::OpenSetting(id) => open(SettingEntry::find(id)?.page),
        _ => None,
    }
}

/// The nodes that bring something in for `id`, along what is on.
fn origins<'a>(graph: &'a FreeGraph, id: &str) -> Vec<&'a GraphNode> {
    let (mut seen, mut next, mut found) = (BTreeSet::from([id.to_owned()]), vec![id.to_owned()], Vec::new());
    while let Some(at) = next.pop() {
        for edge in graph.edges.iter().filter(|edge| edge.to[0] == at && edge.is_enabled()) {
            let from = &edge.from[0];
            if !graph.node_is_enabled_in_graph(from) || !seen.insert(from.clone()) {
                continue;
            }
            match graph.nodes.iter().find(|node| node.id == *from) {
                Some(node) if ports_for_node(node).0.is_empty() => found.push(node),
                _ => next.push(from.clone()),
            }
        }
    }
    found
}

fn feature_of(kind: &str) -> Option<Feature> {
    Feature::ALL.into_iter().find(|feature| feature_kinds(*feature).contains(&kind))
}

/// Tells on each card of `cards` that is on and stands still why it does, for the workflow
/// `project` while it is on.
pub(super) fn explain(project: &Project, cards: &mut [NodeMeta], audience: &LiveAudienceSummary, muted: bool) {
    let off = |feature: Feature| audience.off.iter().find(|(of, _)| *of == feature);
    let voices = [Feature::Tts, Feature::Rvc];
    for card in cards {
        // What it misses, and what others do in its place, is told already.
        if card.card_state != catalog::NodeCardState::StoppedByWorkflow || card.attention.is_some() {
            continue;
        }
        let quiet = |short: astarot_i18n::Key, detail: String, way: Option<InspectorAction>| Some((Idle { short: short.to_string(), detail }, way));
        let own = feature_of(&card.kind);
        if let Some((feature, Some(block))) = own.and_then(off) {
            let short = short(block).to_string();
            card.stands(Idle { short: short.clone(), detail: block.words() }, Some(way_out(block, *feature)));
            card.attention = Some(short);
            continue;
        }
        let panel = |feature: Feature| tr!(words::PANEL_DETAIL, name = feature.label().to_string()).to_string();
        let told = match card.kind.as_str() {
            _ if own.is_some_and(|feature| off(feature).is_some()) => {
                quiet(words::PANEL, panel(own.expect("it is off")), Some(InspectorAction::OpenControlPanel))
            }
            "core.caption" if audience.captions_off => {
                quiet(words::CAPTIONS, words::CAPTIONS_DETAIL.to_string(), Some(InspectorAction::OpenSetting("vr.desktop_overlay")))
            }
            "core.chatbox" if audience.chatbox_off => {
                quiet(words::CHATBOX, words::CHATBOX_DETAIL.to_string(), Some(InspectorAction::OpenSetting("vrchat.send_message_to_vrc")))
            }
            "core.talk_ai" if !audience.talk_live => {
                quiet(words::TALK_AI, words::TALK_AI_DETAIL.to_string(), Some(InspectorAction::OpenCommonSettingsPage(PageId::TalkAi)))
            }
            kind if kind.starts_with("core.file.") && audience.recording_files.is_none() => {
                if origins(&project.graph, &card.id).is_empty() {
                    quiet(words::UPSTREAM_OFF, words::UPSTREAM_OFF_DETAIL.to_string(), None)
                } else {
                    quiet(words::FILES, words::FILES_DETAIL.to_string(), Some(InspectorAction::OpenFiles))
                }
            }
            "core.output" | "core.speaker_output" if audience.tts_live || audience.rvc_live => {
                if card.kind == "core.output" && !audience.virtual_mic_live {
                    quiet(words::VIRTUAL_MIC, words::VIRTUAL_MIC_DETAIL.to_string(), Some(InspectorAction::OpenSetting("device.voice_route")))
                } else if card.kind == "core.speaker_output" && !audience.local_speaker_live && !muted {
                    quiet(words::MONITOR, words::MONITOR_DETAIL.to_string(), Some(InspectorAction::OpenSetting("tts.monitor")))
                } else {
                    None
                }
            }
            // Text that is typed waits for the user, so nothing is wrong with what follows it.
            _ => {
                let sources = origins(&project.graph, &card.id);
                let features: Vec<Feature> = sources.iter().filter_map(|node| feature_of(&node.kind)).filter(|feature| off(*feature).is_some()).collect();
                match features.as_slice() {
                    [] => None,
                    few if few.len() < sources.len() => None,
                    [one] => quiet(words::INPUT, panel(*one), Some(InspectorAction::OpenControlPanel)),
                    _ => quiet(words::INPUT, words::INPUTS_DETAIL.to_string(), Some(InspectorAction::OpenControlPanel)),
                }
            }
        };
        // A voice comes out only where one is made.
        let told = told.or_else(|| {
            (matches!(card.kind.as_str(), "core.output" | "core.speaker_output") && voices.iter().all(|voice| off(*voice).is_some()))
                .then(|| (Idle { short: words::INPUT.to_string(), detail: words::VOICES_DETAIL.to_string() }, Some(InspectorAction::OpenControlPanel)))
        });
        if let Some((idle, way)) = told {
            card.stands(idle, way);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::catalog::NodeCardState;
    use super::search::build_node_catalog_with_state;
    use astarot_core::controller::messages::plan::free_graph::WorkflowTemplate;
    use segal_cpui::ItemMark;

    /// Everything is switched off and no setting is missing.
    fn all_off() -> LiveAudienceSummary {
        LiveAudienceSummary { off: Feature::ALL.map(|feature| (feature, None)).into(), ..Default::default() }
    }

    /// A workflow with every node of `kinds` on, each with an edge from the one before it.
    fn chain(kinds: &[&str]) -> Project {
        let mut project = super::super::tests::sample_projects().default;
        project.graph = WorkflowTemplate::Empty.build_graph("1");
        project.config_summary.populated = false;
        let mut last: Option<String> = None;
        for kind in kinds {
            let id = project.graph.add_node(kind, [0, 0]).unwrap();
            let node = project.graph.nodes.iter_mut().find(|node| node.id == id).unwrap();
            node.confirm_consent();
            node.settings.insert("enabled".into(), true.into());
            if let Some(from) = last.replace(id.clone()) {
                let of = |id: &str| ports_for_kind(&project.graph.nodes.iter().find(|node| node.id == id).unwrap().kind);
                let (output, input) = of(&from).1.iter().find_map(|out| Some((out, of(&id).0.iter().find(|port| port.kind == out.kind)?))).unwrap();
                project.graph.connect_ports(&from, output.id, &id, input.id).unwrap();
            }
        }
        project
    }

    fn cards(project: &Project, audience: &LiveAudienceSummary) -> Vec<NodeMeta> {
        let live = compute_live_node_ids(project, audience);
        let mut cards = build_node_catalog_with_state(project, &project.config_summary, false, &BTreeSet::new(), &live);
        explain(project, &mut cards, audience, false);
        cards
    }

    fn card(project: &Project, audience: &LiveAudienceSummary, kind: &str) -> NodeMeta {
        cards(project, audience).into_iter().find(|card| card.kind == kind).unwrap()
    }

    #[test]
    fn each_kind_of_node_says_what_keeps_it_still_and_leads_there() {
        let _language = astarot_i18n::testing::use_language("en");
        let panel = InspectorAction::OpenControlPanel;
        let speaks = |live: LiveAudienceSummary| LiveAudienceSummary { tts_live: true, off: Vec::new(), ..live };
        let heard = LiveAudienceSummary { mic_live: true, off: Vec::new(), ..Default::default() };
        for (kinds, kind, audience, short, way) in [
            (&["core.mic"][..], "core.mic", all_off(), words::PANEL, panel.clone()),
            (&["core.speaker"], "core.speaker", all_off(), words::PANEL, panel.clone()),
            (&["core.ocr"], "core.ocr", all_off(), words::PANEL, panel.clone()),
            (&["core.mic", "core.asr"], "core.asr", all_off(), words::INPUT, panel.clone()),
            (&["core.mic", "core.asr", "core.translate"], "core.translate", all_off(), words::PANEL, panel.clone()),
            (&["core.mic", "core.asr", "core.caption"], "core.caption", all_off(), words::INPUT, panel.clone()),
            (&["core.mic", "core.asr", "core.caption"], "core.caption", LiveAudienceSummary { captions_off: true, ..all_off() }, words::CAPTIONS,
                InspectorAction::OpenSetting("vr.desktop_overlay")),
            (&["core.speaker", "core.asr", "core.caption"], "core.caption", LiveAudienceSummary { captions_off: true, listening_live: true, ..Default::default() }, words::CAPTIONS,
                InspectorAction::OpenSetting("vr.desktop_overlay")),
            (&["core.mic", "core.asr", "core.chatbox"], "core.chatbox", LiveAudienceSummary { chatbox_off: true, ..heard.clone() }, words::CHATBOX,
                InspectorAction::OpenSetting("vrchat.send_message_to_vrc")),
            (&["core.mic", "core.asr", "core.file.txt"], "core.file.txt", heard.clone(), words::FILES, InspectorAction::OpenFiles),
            (&["core.chat", "core.tts.voicevox", "core.output"], "core.tts.voicevox", all_off(), words::PANEL, panel.clone()),
            (&["core.chat", "core.tts.voicevox", "core.output"], "core.output", all_off(), words::INPUT, panel.clone()),
            (&["core.chat", "core.tts.voicevox", "core.output"], "core.output", speaks(LiveAudienceSummary { local_speaker_live: true, ..Default::default() }),
                words::VIRTUAL_MIC, InspectorAction::OpenSetting("device.voice_route")),
            (&["core.chat", "core.tts.voicevox", "core.speaker_output"], "core.speaker_output", speaks(LiveAudienceSummary { virtual_mic_live: true, ..Default::default() }),
                words::MONITOR, InspectorAction::OpenSetting("tts.monitor")),
        ] {
            let told = card(&chain(kinds), &audience, kind);
            assert_eq!(told.card_state, NodeCardState::StoppedByWorkflow, "{kinds:?} {kind}");
            assert_eq!((told.face(), told.leads().cloned()), ((ItemMark::Off, short.to_string()), Some(way)), "{kinds:?} {kind}");
            let idle = told.idle.as_ref().unwrap();
            assert!(told.status_line.ends_with(&idle.short) && !idle.detail.contains("{{"), "{idle:?} {}", told.status_line);
            assert!(told.way.as_ref().and_then(way_label).is_some_and(|label| !label.is_empty()), "{kind}");
        }
    }

    #[test]
    fn a_node_that_runs_waits_for_the_user_or_is_off_gives_no_reason() {
        let typed = chain(&["core.chat", "core.translate", "core.chatbox"]);
        for kind in ["core.chat", "core.chatbox"] {
            let waits = card(&typed, &all_off(), kind);
            assert_eq!((waits.face(), waits.way), ((ItemMark::Off, String::new()), None), "{kind}");
        }
        // One of two inputs that can still bring something.
        let mut both = chain(&["core.mic", "core.asr", "core.caption"]);
        let caption = both.graph.nodes.iter().find(|node| node.kind == "core.caption").unwrap().id.clone();
        let chat = both.graph.add_node("core.chat", [0, 0]).unwrap();
        both.graph.set_node_enabled(&chat, true).unwrap();
        let (out, input) = (ports_for_kind("core.chat").1[0].id, ports_for_kind("core.caption").0[0].id);
        both.graph.connect_ports(&chat, out, &caption, input).unwrap();
        assert_eq!(card(&both, &all_off(), "core.caption").idle, None);

        let mut project = chain(&["core.mic", "core.asr"]);
        let live = LiveAudienceSummary { mic_live: true, ..Default::default() };
        assert!(cards(&project, &live).iter().all(|card| card.card_state == NodeCardState::Running && card.idle.is_none() && card.leads().is_none()));
        let mic = project.graph.nodes[0].id.clone();
        project.graph.set_node_enabled(&mic, false).unwrap();
        let off = card(&project, &all_off(), "core.mic");
        assert_eq!((off.card_state, off.idle), (NodeCardState::SelfOff, None));
    }

    #[test]
    fn what_a_feature_misses_is_told_in_its_words_and_leads_to_where_it_is_provided() {
        let _language = astarot_i18n::testing::use_language("en");
        let block = |reason: &str, action: &str| {
            Block { reason: reason.into(), action: Some(action.into()), missing: Vec::new(), budget: None }
        };
        let project = chain(&["core.mic", "core.asr", "core.translate"]);
        for (feature, kind, block, way) in [
            (Feature::MicInput, "core.mic", block("asr_engine", "transcription"), InspectorAction::OpenSetting("transcription.engine")),
            (Feature::Translation, "core.translate", block("translation_model", "translation"), InspectorAction::OpenSetting("translation.downloads")),
            (Feature::MicInput, "core.mic", block("mic_device", "device"), InspectorAction::OpenCommonSettingsPage(PageId::Device)),
        ] {
            let audience = LiveAudienceSummary { off: vec![(feature, Some(block.clone()))], ..Default::default() };
            let told = card(&project, &audience, kind);
            assert_eq!((told.face(), told.way.clone()), ((ItemMark::Attention, short(&block).to_string()), Some(way)), "{kind}");
            assert_eq!(told.idle.map(|idle| idle.detail), Some(block.words()), "{kind}");
        }
        // What the card itself misses is shorter, and leads to its page.
        let mut unset = project.clone();
        unset.config_summary.populated = true;
        unset.config_summary.auto_mic_select = false;
        unset.config_summary.mic_device = String::new();
        let told = card(&unset, &all_off(), "core.mic");
        assert_eq!(told.face(), (ItemMark::Attention, ng::stage2::SUMMARY_DEVICE_UNSET.to_string()));
        assert_eq!(told.way, Some(InspectorAction::OpenCommonSettingsPage(PageId::Device)));
    }

    #[test]
    fn every_setting_a_card_leads_to_exists() {
        for id in ["transcription.engine", "transcription.downloads", "translation.downloads", "vr.desktop_overlay", "vrchat.send_message_to_vrc", "device.voice_route", "tts.monitor"] {
            assert!(SettingEntry::find(id).is_some(), "{id}");
        }
    }

    #[test]
    fn file_node_alone_explains_upstream_is_off_instead_of_opening_empty_save_modal() {
        let _language = astarot_i18n::testing::use_language("en");
        let mut project = chain(&["core.mic", "core.asr", "core.file.srt"]);
        let mic = project.graph.nodes[0].id.clone();
        let asr = project.graph.nodes[1].id.clone();
        project.graph.set_node_enabled(&mic, false).unwrap();
        project.graph.set_node_enabled(&asr, false).unwrap();
        let srt = card(&project, &all_off(), "core.file.srt");
        assert_eq!(srt.idle.as_ref().map(|idle| idle.short.as_str()), Some(words::UPSTREAM_OFF.to_string().as_str()));
        assert_eq!(srt.way, None, "must not offer Choose a folder when upstream is off");
    }
}
