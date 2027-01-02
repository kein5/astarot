//! Node metadata, localized labels, and coordinate-independent Search & List drawer
//! for the C-plan node graph canvas.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use astarot_core::controller::messages::plan::Project;
use astarot_core::controller::messages::plan::runtimes;
use astarot_core::controller::messages::plan::free_graph::{
    GraphNode, NodeConfigSummary, PortKind, ports_for_node, requires_consent_kind,
};
use astarot_i18n::keys::node_graph as ng;
use astarot_i18n::{Key, tr};
use cpui::accesskit::Role;
use cpui::{Font, FontWeight, Key as CpuiKey, Sizing, Ui};
use segal_cpui::{ItemMark, ReadoutTone, SegalTheme};
use unicode_normalization::UnicodeNormalization;

use crate::settings_frame::PageId;

use super::catalog::{
    NodeCardState, display_kind_name, format_card_status_line, real_status_summary,
};

/// Logical lane grouping used by the narrow vertical layout and Search & List display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeLane {
    Outgoing,
    Incoming,
    Files,
}

/// Resolved presentation info for one node on the graph.
#[derive(Debug, Clone)]
pub struct NodeMeta {
    pub id: String,
    pub kind: String,
    pub number: usize,
    pub title: String,
    pub kind_name: String,
    pub destination: String,
    pub summary: String,
    /// What is chosen, each with its name, as the card shows it under its settings.
    pub(super) values: Vec<(String, String)>,
    pub status_line: String,
    /// A stopped node can still need attention. Never infer this from localized text.
    pub(super) attention: Option<String>,
    /// A running per-app speaker capture that is waiting for its target application to start.
    pub(super) waiting: Option<String>,
    /// Why it stands still while its workflow is on.
    pub(super) idle: Option<super::idle::Idle>,
    /// Where what keeps it from running is changed ([`NodeMeta::leads`]).
    pub(super) way: Option<super::inspector::InspectorAction>,
    /// Where a running output goes, then its summary, for the details.
    pub(super) outlet: Option<String>,
    /// The number and the name of the node whose settings run in place of this one's.
    pub(super) replaced_by: Option<String>,
    pub level: Option<f32>,
    pub card_state: NodeCardState,
    pub needs_confirm: bool,
    /// Whether a node that asks before it is switched on has been confirmed.
    pub confirmed: bool,
    pub lane: NodeLane,
    pub primary_port: PortKind,
    pub enabled: bool,
    pub route_id: Option<&'static str>,
    pub settings_page: Option<PageId>,
    pub search_blob: String,
}

impl NodeMeta {
    /// The mark at the foot of the card and the words beside it. There are words only when something
    /// is to be done or awaited, or when others get what the node sends: the mark and the switch tell
    /// the rest, and what is chosen stands under the settings.
    pub(super) fn face(&self) -> (ItemMark, String) {
        let words = match self.card_state {
            NodeCardState::SelfOff | NodeCardState::StoppedByWorkflow | NodeCardState::EmergencyStopped => match &self.attention {
                Some(reason) => return (ItemMark::Attention, reason.clone()),
                None => return (ItemMark::Off, self.idle.as_ref().map(|idle| idle.short.clone()).unwrap_or_default()),
            },
            NodeCardState::Running => match &self.waiting {
                Some(reason) => return (ItemMark::Attention, reason.clone()),
                None => super::catalog::outlet_words(&self.kind),
            },
            NodeCardState::Starting => Some(ng::stage2::STATUS_PREFIX_STARTING),
            NodeCardState::Failed => match &self.attention {
                Some(why) => return (ItemMark::Failed, why.clone()),
                None => Some(ng::stage2::STATUS_PREFIX_FAILED),
            },
            NodeCardState::ConsentRequired => Some(ng::RESTORE_CARD),
            NodeCardState::StoppedBySafeMode => Some(ng::stage2::STATUS_PREFIX_SAFE_MODE),
            NodeCardState::InputDisconnected => Some(ng::stage2::STATUS_PREFIX_DISCONNECTED),
        };
        (self.card_state.mark(), words.map(|words| words.to_string()).unwrap_or_default())
    }

    /// A node that is on and stands still in the applied workflow says when its feature is on its
    /// way, or why it did not start.
    pub(super) fn show_start(&mut self, audience: &super::LiveAudienceSummary) {
        if self.card_state != NodeCardState::StoppedByWorkflow {
            return;
        }
        let of_card = |feature| super::feature_kinds(feature).contains(&self.kind.as_str());
        let told = if audience.starting.iter().any(|&feature| of_card(feature)) {
            self.card_state = NodeCardState::Starting;
            &self.summary
        } else if let Some((feature, why)) = audience.failed.iter().find(|(feature, _)| of_card(*feature)) {
            self.card_state = NodeCardState::Failed;
            self.way = Some(super::inspector::InspectorAction::OpenCommonSettingsPage(feature.page()));
            self.attention.insert(why.lines().next().unwrap_or_default().to_owned())
        } else {
            return;
        };
        self.status_line = format_card_status_line(&self.kind, self.card_state, told);
    }

    /// Where the words of [`NodeMeta::face`] lead.
    pub(super) fn leads(&self) -> Option<&super::inspector::InspectorAction> {
        use NodeCardState::*;
        self.way.as_ref().filter(|_| !matches!(self.card_state, Running | Starting | ConsentRequired | InputDisconnected))
    }

    /// Says why the node stands still in place of what is chosen for it.
    pub(super) fn stands(&mut self, idle: super::idle::Idle, way: Option<super::inspector::InspectorAction>) {
        self.status_line = format_card_status_line(&self.kind, self.card_state, &idle.short);
        self.idle = Some(idle);
        self.way = way;
    }
}

/// Normalizes text using NFKC and lowercase folding (matching `settings_frame/search.rs`).
pub fn normalize_search(text: &str) -> String {
    text.nfkc().collect::<String>().to_lowercase()
}

/// The name of a type of port. Every port's own name starts with it.
pub fn port_label(kind: PortKind) -> Key {
    match kind {
        PortKind::Audio => ng::PORT_AUDIO,
        PortKind::Text => ng::PORT_TEXT,
        PortKind::Event => ng::PORT_EVENT,
        PortKind::Image => ng::PORT_IMAGE,
    }
}

/// Route ID associated with a node, when it belongs to one of the four configurable routes.
pub fn route_id_for_node(id: &str) -> Option<&'static str> {
    match id {
        "in.mic" | "asr.mic" | "tx.mic" => Some("mic_chatbox"),
        "in.chat" | "tx.chat" => Some("chat_chatbox"),
        "in.speaker" | "asr.speaker" | "tx.speaker" => Some("speaker_caption"),
        "in.ocr" | "tx.ocr" => Some("ocr_caption"),
        _ => None,
    }
}

/// Matching Common settings page for a node kind.
pub fn settings_page_for_kind(kind: &str) -> Option<PageId> {
    match runtimes::feature_of(kind) {
        "core.mic" | "core.speaker" | "core.output" | "core.speaker_output" => Some(PageId::Device),
        "core.asr" | "core.glossary" => Some(PageId::Transcription),
        "core.translate" => Some(PageId::Translation),
        "core.chatbox" | "core.chat" => Some(PageId::Vrchat),
        "core.caption" => Some(PageId::Vr),
        "core.tts" => Some(PageId::Tts),
        "core.rvc" => Some(PageId::Rvc),
        "core.ocr" => Some(PageId::Ocr),
        "core.talk_ai" => Some(PageId::TalkAi),
        "core.avatar_link" => Some(PageId::ExperimentalFeatures),
        "core.plugin" => Some(PageId::Plugins),
        _ => None,
    }
}

/// Builds ordered metadata for every node in `project` following
/// [`astarot_core::controller::messages::plan::free_graph::FreeGraph::logical_order`].
pub fn build_node_catalog(project: &Project) -> Vec<NodeMeta> {
    let empty = BTreeSet::new();
    let all_ids: BTreeSet<String> = project.graph.nodes.iter().map(|n| n.id.clone()).collect();
    build_node_catalog_with_state(project, &project.config_summary, false, &empty, &all_ids)
}

/// Builds ordered metadata enriched with live runtime state (emergency stop, safe mode holds,
/// per-node live execution state, missing inputs, and real config summary values).
pub fn build_node_catalog_with_state(
    project: &Project,
    config_summary: &NodeConfigSummary,
    emergency_stopped: bool,
    safe_mode_blocked: &BTreeSet<String>,
    live_nodes: &BTreeSet<String>,
) -> Vec<NodeMeta> {
    let order = project.graph.logical_order();
    let mut catalog = Vec::with_capacity(order.len());
    for (idx, id) in order.iter().enumerate() {
        let Some(node) = project.graph.nodes.iter().find(|n| &n.id == id) else {
            continue;
        };
        let replaced_by = project.used_instead(id).map(|used| {
            let at = order.iter().position(|other| *other == used.id).map_or(0, |at| at + 1);
            format!("{at:02} {}", node_title(used))
        });
        catalog.push(describe_node(
            project,
            &own_values(config_summary, node),
            replaced_by,
            node,
            idx + 1,
            emergency_stopped,
            safe_mode_blocked.contains(&node.id),
            live_nodes.contains(&node.id),
        ));
    }
    catalog
}

pub(crate) fn node_title(node: &GraphNode) -> String {
    node.custom_name().map(str::to_owned).unwrap_or_else(|| display_kind_name(&node.kind))
}

/// Put the distinguishing part first so it survives a narrow drawer.
/// A stable ID is the last resort when even the upstream names coincide.
pub(crate) fn distinct_titles<'a>(project: &Project, ids: impl Iterator<Item = &'a str>) -> BTreeMap<&'a str, String> {
    let ids: BTreeSet<_> = ids.collect();
    let titles: BTreeMap<_, _> = project.graph.nodes.iter().map(|n| (n.id.as_str(), node_title(n))).collect();
    let mut upstream = BTreeMap::new();
    for edge in &project.graph.edges {
        if let Some(name) = titles.get(edge.from[0].as_str()) {
            upstream.entry(edge.to[0].as_str()).or_insert(name);
        }
    }
    let mut names = BTreeMap::new();
    let mut pairs = BTreeMap::new();
    for &id in &ids {
        *names.entry(titles.get(id)).or_insert(0) += 1;
        *pairs.entry((titles.get(id), upstream.get(id))).or_insert(0) += 1;
    }
    ids.into_iter().map(|id| {
        let title = titles.get(id);
        let source = upstream.get(id);
        let name = title.map_or(id, String::as_str);
        let label = if names[&title] == 1 {
            name.to_owned()
        } else if let Some(source) = source && pairs[&(title, Some(source))] == 1 {
            format!("{source} → {name}")
        } else {
            format!("{id} · {name}")
        };
        (id, label)
    }).collect()
}

/// A button that opens `node`. Words too long for the line are cut in the middle, where the name
/// is; the hint and assistive technology have them whole.
pub(crate) fn open_node_button(ui: &mut Ui<'_>, theme: &SegalTheme, node: &GraphNode) -> cpui::Response {
    outline_button_in_room(ui, theme, &tr!(astarot_i18n::keys::node_graph::settings::OPEN_NODE, name = node_title(node)).to_string())
}

/// [`open_node_button`] as the link under what is wrong with `node`.
pub(crate) fn open_node_link(ui: &mut Ui<'_>, theme: &SegalTheme, node: &GraphNode) -> cpui::Response {
    named_node_link(ui, theme, &node_title(node))
}

pub(crate) fn named_node_link(ui: &mut Ui<'_>, theme: &SegalTheme, name: &str) -> cpui::Response {
    let whole = tr!(astarot_i18n::keys::node_graph::settings::OPEN_NODE, name = name).to_string();
    // The paddings of the link, and its arrow.
    let room = ui.available_width() - 40.0;
    let shown = segal_cpui::middle_ellipsis(&whole, room, |words| ui.font_system().measure(Font::ui(ui.theme().font_size_sm), words).ceil());
    segal_cpui::text_link(ui, theme, &shown, (shown != whole).then_some(whole.as_str()))
}

/// An outlined button that says `whole`. Where that is wider than the room, the button shows its
/// beginning and its end, and its tooltip and its name say all of it.
pub(crate) fn outline_button_in_room(ui: &mut Ui<'_>, theme: &SegalTheme, whole: &str) -> cpui::Response {
    let base = ui.theme();
    // CPUI's button: a padding and a line on each side.
    let room = ui.available_width() - 2.0 * (1.75 * base.spacing + 1.0);
    let shown = segal_cpui::middle_ellipsis(whole, room, |words| ui.font_system().measure(Font::ui(base.font_size), words).ceil());
    let response = ui.button(&shown).outline().aria_label(whole).response();
    if shown != whole {
        segal_cpui::tooltip(ui, theme, &response, whole);
    }
    response
}

/// The common settings with what the node holds for itself over them, for the words on its card.
fn own_values<'a>(common: &'a NodeConfigSummary, node: &GraphNode) -> Cow<'a, NodeConfigSummary> {
    if !node.has_own() {
        return Cow::Borrowed(common);
    }
    let mut own = common.clone();
    if node.kind == "core.speaker"
        && let Some(app) = node.speaker_app()
    {
        own.speaker_device = app.display_label().to_owned();
        own.auto_speaker_select = false;
    } else if let Some(device) = node.capture_choice() {
        let (name, auto) = match node.kind.as_str() {
            "core.mic" => (&mut own.mic_device, &mut own.auto_mic_select),
            _ => (&mut own.speaker_device, &mut own.auto_speaker_select),
        };
        // While both follow the default, the common settings know the device.
        if !(device.auto && *auto) {
            *name = device.name;
            *auto = device.auto;
        }
    }
    if let Some((id, name)) = node.output_choice().filter(|_| own.voice_routing != "managed") {
        own.virtual_mic_device = if name.is_empty() { id } else { name }.to_owned();
    }
    if let Some(pitch) = node.own_pitch() {
        own.rvc_pitch = pitch;
    }
    if let Some((engine, voice)) = node.own_engine_voice() {
        own.voices = std::mem::take(&mut own.voices).with(engine, voice);
    }
    Cow::Owned(own)
}

#[allow(clippy::too_many_arguments)]
fn describe_node(
    project: &Project,
    config_summary: &NodeConfigSummary,
    replaced_by: Option<String>,
    node: &GraphNode,
    number: usize,
    emergency_stopped: bool,
    stopped_by_safe_mode: bool,
    node_running: bool,
) -> NodeMeta {
    let route_id = route_id_for_node(&node.id);
    let enabled = project.graph.node_is_enabled(&node.id, &project.routes);
    let missing_input = project.graph.node_has_missing_input(&node.id);

    let lane = if node.id.starts_with("out.file.") || node.kind.starts_with("core.file.") {
        NodeLane::Files
    } else if matches!(
        node.id.as_str(),
        "in.speaker" | "asr.speaker" | "tx.receive" | "tx.speaker" | "in.ocr" | "tx.ocr" | "out.caption"
    ) || matches!(node.kind.as_str(), "core.speaker" | "core.ocr" | "core.screen_region" | "core.caption")
    {
        NodeLane::Incoming
    } else {
        NodeLane::Outgoing
    };

    let destination = match node.id.as_str() {
        "in.mic" | "asr.mic" | "tx.send" | "tx.mic" | "in.chat" | "tx.chat" | "out.chatbox" => ng::dest::CHATBOX.to_string(),
        "in.speaker" | "asr.speaker" | "tx.receive" | "tx.speaker" | "in.ocr" | "tx.ocr" | "out.caption" => ng::dest::CAPTION.to_string(),
        "tts.self" | "rvc.self" | "out.audio" => ng::dest::VOICE_OUTPUT.to_string(),
        id if id.starts_with("out.file.") => ng::dest::FILE_OUTPUT.to_string(),
        _ => match node.kind.as_str() {
            "core.chatbox" => ng::dest::CHATBOX.to_string(),
            "core.caption" => ng::dest::CAPTION.to_string(),
            "core.output" | "core.speaker_output" => ng::dest::VOICE_OUTPUT.to_string(),
            k if k.starts_with("core.file.") => ng::dest::FILE_OUTPUT.to_string(),
            _ => ng::dest::NEXT_STAGE.to_string(),
        },
    };

    let kind_name = display_kind_name(&node.kind);
    let title = node_title(node);

    let summary = real_status_summary(node, project, config_summary);

    // State precedence:
    // 1. Self OFF (stays Off/Stopped even during emergency stop per screen rules)
    // 2. Emergency Stopped
    // 3. Safe Mode Stopped (amber reason)
    // 4. Input Disconnected (amber reason)
    // 5. Workflow Stopped
    // 6. Running
    let card_state = if !enabled {
        NodeCardState::SelfOff
    } else if emergency_stopped {
        NodeCardState::EmergencyStopped
    } else if stopped_by_safe_mode {
        NodeCardState::StoppedBySafeMode
    } else if missing_input {
        NodeCardState::InputDisconnected
    } else if !node_running {
        NodeCardState::StoppedByWorkflow
    } else {
        NodeCardState::Running
    };
    let needs_confirm = requires_consent_kind(&node.kind);
    // Plugin grants are local to the device. Panel::decorate supplies their failures.
    let pending = needs_confirm && node.kind != "core.plugin" && !node.consent_confirmed();
    let missing = super::catalog::missing_setup(&node.kind, config_summary).filter(|_| !pending);
    let settings_page = settings_page_for_kind(&node.kind);
    let way = match card_state {
        NodeCardState::StoppedBySafeMode => Some(super::inspector::InspectorAction::OpenResources),
        // Nothing in the settings makes a service run on this system, and the details of the node
        // have the voices to choose from.
        _ => settings_page
            .filter(|_| missing.is_some_and(|missing| ![ng::stage2::SUMMARY_WINDOWS_ONLY, ng::stage2::SUMMARY_LINUX_ONLY, ng::stage2::SUMMARY_VOICE_UNSET].contains(&missing)))
            .map(super::inspector::InspectorAction::OpenCommonSettingsPage),
    };
    let attention = if pending {
        Some(ng::stage2::STATUS_CONSENT_REQUIRED.to_string())
    } else if let Some(missing) = missing {
        Some(missing.to_string())
    } else {
        replaced_by.as_ref().map(|name| tr!(ng::settings::USES_OTHER, name = name.as_str()).to_string())
    };
    let outlet = (card_state == NodeCardState::Running)
        .then(|| super::catalog::outlet_words(&node.kind)).flatten()
        .map(|words| format!("{words} ・ {summary}"));
    let status_line = if pending && card_state.mark() == ItemMark::Off {
        format_card_status_line(&node.kind, card_state, &ng::stage2::STATUS_CONSENT_REQUIRED.to_string())
    } else if let Some(told) = attention.as_ref().filter(|_| replaced_by.is_some() && card_state != NodeCardState::InputDisconnected) {
        // An unconnected input is the first thing to fix, and two reasons do not fit on the line.
        format_card_status_line(&node.kind, card_state, told)
    } else if card_state == NodeCardState::Running {
        format!("{}  {}", ng::STATE_RUNNING, outlet.as_ref().unwrap_or(&summary))
    } else {
        format_card_status_line(&node.kind, card_state, &summary)
    };

    let (in_ports, out_ports) = ports_for_node(node);
    let primary_port = out_ports
        .first()
        .or_else(|| in_ports.first())
        .map_or(PortKind::Text, |p| p.kind);

    // Searchable active-language + English reference terms (Report C §3).
    let aliases = alias_words(&node.kind);
    let search_blob = normalize_search(&format!(
        "{:02} {} {} {} {} {} {} {} {}",
        number, node.id, node.kind, title, kind_name, destination, summary, status_line, aliases
    ));

    NodeMeta {
        id: node.id.clone(),
        kind: node.kind.clone(),
        number,
        title,
        kind_name,
        destination,
        summary,
        values: super::catalog::node_values(node, project, config_summary).into_iter().map(|(name, value)| (name.to_string(), value)).collect(),
        status_line,
        attention,
        waiting: None,
        idle: None,
        way,
        outlet,
        replaced_by,
        level: None,
        card_state,
        needs_confirm,
        confirmed: node.consent_confirmed(),
        lane,
        primary_port,
        enabled,
        route_id,
        settings_page,
        search_blob,
    }
}

/// Other words to find a kind by, in the language of the screen and in English.
pub(super) fn alias_words(kind: &str) -> String {
    legacy_alias_key(kind).map(|key| format!("{key} {}", key.reference_text())).unwrap_or_default()
}

fn legacy_alias_key(kind: &str) -> Option<Key> {
    Some(match runtimes::feature_of(kind) {
        "core.mic" => ng::aliases::MIC,
        "core.chat" => ng::aliases::CHAT,
        "core.focused_text_input" => ng::aliases::FOCUSED_TEXT_INPUT,
        "core.speaker" => ng::aliases::SPEAKER,
        "core.ocr" => ng::aliases::OCR,
        "core.asr" => ng::aliases::ASR,
        "core.translate" => ng::aliases::TRANSLATE,
        "core.tts" => ng::aliases::TTS,
        "core.rvc" => ng::aliases::RVC,
        "core.chatbox" => ng::aliases::CHATBOX,
        "core.caption" => ng::aliases::CAPTION,
        "core.output" => ng::aliases::OUTPUT,
        "core.file.txt" => ng::aliases::FILE_TXT,
        "core.file.srt" => ng::aliases::FILE_SRT,
        "core.file.translated_srt" => ng::aliases::FILE_TRANSLATED_SRT,
        "core.file.wav" => ng::aliases::FILE_WAV,
        _ => return None,
    })
}

/// Filters `catalog` by `query` using NFKC + case-insensitive substring matching.
/// An empty query returns the full ordered list.
pub fn filter_catalog<'a>(catalog: &'a [NodeMeta], query: &str) -> Vec<&'a NodeMeta> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return catalog.iter().collect();
    }
    let tokens: Vec<String> = trimmed.split_whitespace().map(normalize_search).collect();
    catalog
        .iter()
        .filter(|meta| tokens.iter().all(|tok| meta.search_blob.contains(tok.as_str())))
        .collect()
}

/// Events emitted by the Search & List drawer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchAction {
    JumpToNode(String),
    Close,
}

#[derive(Debug)]
struct PendingJump {
    deferred_at: std::time::Duration,
    query: String,
    highlight: usize,
    target: String,
}

/// Stateful Search & List panel (first-class keyboard & screen-reader path per Report C §3).
#[derive(Debug, Default)]
pub struct SearchPanel {
    pub query: String,
    pub highlight: usize,
    pending_jump: Option<PendingJump>,
    focus_input: bool,
    input_focused: bool,
    close_focus: Option<cpui::Id>,
    input_id: Option<cpui::Id>,
    selection: Option<std::ops::Range<usize>>,
    result_layout: Option<(bool, bool, f32, f32)>,
    last_layout: Option<(f32, f32, f32)>,
}

impl SearchPanel {
    pub(super) fn editing_query(&self) -> bool {
        self.focus_input || self.input_focused
    }

    pub fn request_focus(&mut self) {
        // Reopening search preserves the query, but starts a new interaction.
        self.pending_jump = None;
        self.focus_input = true;
    }

    pub fn clear(&mut self) {
        self.pending_jump = None;
        self.last_layout = None;
        self.input_id = None;
        self.selection = None;
        self.input_focused = false;
        self.close_focus = None;
        self.result_layout = None;
        self.query.clear();
        self.highlight = 0;
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        catalog: &[NodeMeta],
        selected_id: Option<&str>,
    ) -> Option<SearchAction> {
        let width = ui.available_width();
        self.show_in_rect(ui, theme, catalog, selected_id, cpui::Rect::new(0., 0., width, f32::INFINITY))
    }

    pub(super) fn show_in_rect(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        catalog: &[NodeMeta],
        selected_id: Option<&str>,
        rect: cpui::Rect,
    ) -> Option<SearchAction> {
        let scale = theme.ui_scaling_percent as f32 / 100.;
        // Keep three full-height rows when a wide, shallow drawer can share its header.
        let inline = rect.h < 170. * scale || (rect.w >= 400. * scale && rect.h < 212. * scale);
        let condensed = inline && rect.w < 400. * scale;
        let stacked = !inline && rect.w < 300. * scale;
        let gap = if inline { 2. } else { theme.spacing.small };
        let layout = (rect.w, rect.h, scale);
        let resized = self.last_layout.replace(layout).is_some_and(|old| old != layout);
        let mut action = None;
        let mut matches = filter_catalog(catalog, &self.query);
        if matches.is_empty() {
            self.highlight = 0;
        } else if self.highlight >= matches.len() {
            self.highlight = matches.len() - 1;
        }

        ui.column()
            .fill()
            .px(theme.spacing.small)
            .py(gap)
            .gap(gap)
            .bg(theme.palette.surface_elevated)
            .children(segal_cpui::on_raised(theme, |ui| {
                let title = |ui: &mut Ui<'_>| {
                    ui.text(tr!(ng::SEARCH_LIST))
                        .text_size(theme.typography.subheading)
                        .font_weight(FontWeight::SEMIBOLD);
                };
                let count = |ui: &mut Ui<'_>| {
                    ui.text(tr!(ng::SEARCH_RESULTS_COUNT, count = matches.len()))
                        .text_size(theme.typography.description)
                        .text_color(theme.palette.secondary_text);
                };
                let mut track_close = |ui: &mut Ui<'_>, button: cpui::Response, action: &mut Option<SearchAction>| {
                    // The header and the inline row give Close different parent IDs.
                    let restore = self.close_focus.is_some_and(|old| old != button.id()) && !self.focus_input;
                    if restore { ui.focus(&button); }
                    self.close_focus = (restore || button.focused()).then_some(button.id());
                    // The button was drawn before focus could move to its new parent.
                    if button.clicked() || (restore && ui.input().preedit.is_empty()
                        && (ui.take_key(CpuiKey::Enter) || ui.take_key(CpuiKey::Space))) {
                        *action = Some(SearchAction::Close);
                    }
                };
                let close = |ui: &mut Ui<'_>| ui.button(tr!(ng::INSPECTOR_CLOSE)).small().ghost().response();
                if !inline {
                    if !stacked {
                        let close = segal_cpui::compact_controls::list_header(ui, theme, &ng::SEARCH_LIST.to_string(),
                            &tr!(ng::SEARCH_RESULTS_COUNT, count = matches.len()).to_string(), &ng::INSPECTOR_CLOSE.to_string());
                        track_close(ui, close, &mut action);
                    } else {
                        segal_cpui::view!(ui, theme, {
                            <row class="w-full items-center gap-sm">
                                {
                                    segal_cpui::view!(ui, theme, {
                                        <col class="w-full">
                                            {
                                                title(ui);
                                                count(ui);
                                            }
                                        </col>
                                    });
                                    let button = close(ui);
                                    track_close(ui, button, &mut action);
                                }
                            </row>
                        });
                    }
                }
                // CPUI stores Undo by widget ID. Keep the same keyed row and input
                // even when the title and controls move onto the input row.
                let field = ui.key("search-row", |ui| {
                    ui.row().w_fill().items_center().gap(theme.spacing.small).children(|ui| {
                        if inline && !condensed { title(ui); }
                        let field = ui.key("query", |ui| {
                            if !inline && !stacked {
                                return segal_cpui::compact_controls::list_input(ui, &mut self.query,
                                    &ng::SEARCH_LIST.to_string(), &ng::SEARCH_PLACEHOLDER.to_string());
                            }
                            let field = ui.text_input(&mut self.query)
                                .w_fill()
                                .placeholder(if stacked || inline {
                                    ng::SEARCH_PLACEHOLDER_SHORT.to_string()
                                } else {
                                    ng::SEARCH_PLACEHOLDER.to_string()
                                })
                                .aria_label(tr!(ng::SEARCH_LIST));
                            if inline { field.small() } else { field }.response()
                        });
                        if !self.query.is_empty() && ui.button(tr!(ng::CLEAR_SEARCH)).small().ghost().response().clicked() {
                            self.query.clear();
                            self.highlight = 0;
                            ui.focus(&field);
                        }
                        if inline && !condensed { count(ui); }
                        if inline {
                            let button = close(ui);
                            track_close(ui, button, &mut action);
                        }
                        field
                    })
                });
                if !inline && !stacked {
                    segal_cpui::tooltip(ui, theme, &field, tr!(ng::SEARCH_PLACEHOLDER));
                }
                let previous = self.highlight;
                let moved = self.input_id.replace(field.id()).is_some_and(|old| old != field.id());
                // With a separate header keep full-size targets until three compact
                // rows fit. Include list padding and the two one-pixel dividers.
                let controls = ui.theme();
                let header = controls.control_height_sm + controls.control_height + 4. * gap;
                let compact_height = 26.;
                let three_rows = 4. + 3. * compact_height + 2.;
                // The inline field frees a header row. Keep full-size targets if
                // three results still fit above the output bar.
                let full_height = 34.;
                let inline_room = rect.h - controls.control_height_sm - 3. * gap;
                let dense = scale <= 1. && rect.h < 300. && if inline {
                    inline_room < 4. + 3. * full_height + 2.
                } else {
                    rect.h >= header + three_rows
                };
                let row_height = if dense { compact_height } else { full_height } * scale.max(1.);
                let geometry = (inline, stacked, row_height, scale);
                let reflow = self.result_layout.replace(geometry).is_some_and(|old| old != geometry);
                if std::mem::take(&mut self.focus_input) || (moved && self.input_focused) {
                    ui.focus(&field);
                }
                // CPUI keys the caret by parent. Preserve both ends when the input changes rows.
                if moved && !field.changed() && let Some(selection) = self.selection.take() {
                    ui.select_text(&field, selection);
                } else {
                    self.selection = ui.text_selection(&field).map(|s| s.anchor..s.caret);
                }
                self.input_focused = field.focused();
                if field.changed() {
                    self.highlight = 0;
                    matches = filter_catalog(catalog, &self.query);
                }
                if field.focused() && ui.input().preedit.is_empty() {
                    if ui.take_key(CpuiKey::Down) && !matches.is_empty() {
                        self.highlight = (self.highlight + 1).min(matches.len() - 1);
                    }
                    if ui.take_key(CpuiKey::Up) && !matches.is_empty() {
                        self.highlight = self.highlight.saturating_sub(1);
                    }
                }
                // Escape may already have blurred the text input.
                if (field.focused() || field.lost_focus()) && ui.input().preedit.is_empty()
                    && ui.take_key(CpuiKey::Escape)
                {
                    action = Some(SearchAction::Close);
                }

                // Ordered result list.
                let mut visible = false;
                if matches.is_empty() {
                    segal_cpui::view!(ui, theme, {
                        <status_readout tone={ReadoutTone::Info} message={&ng::SEARCH_EMPTY.to_string()} />
                    });
                } else {
                    let mut candidate = None;
                    let mut highlighted_row = None;
                    let mut focused_row = None;
                    let (_, area) = ui.scroll().fill().children_with_response(|ui| {
                        ui.column()
                            .w_fill()
                            .py(2.0)
                            .gap(1.0)
                            .children(|ui| {
                                const ROW_KEYS: [CpuiKey; 2] = [CpuiKey::Enter, CpuiKey::Space];
                                for (idx, meta) in matches.iter().enumerate() {
                                    let is_highlighted = idx == self.highlight;
                                    let is_selected = selected_id == Some(meta.id.as_str());
                                    let state_word = if meta.enabled {
                                        ng::STATUS_ON.to_string()
                                    } else {
                                        ng::STATUS_OFF.to_string()
                                    };
                                    let separate = !meta.title.contains(&meta.destination);
                                    let short = if meta.destination == ng::dest::CHATBOX.to_string() {
                                        ng::settings::SHORT_CHAT.to_string()
                                    } else if meta.destination == ng::dest::VOICE_OUTPUT.to_string() {
                                        ng::settings::SHORT_AUDIO.to_string()
                                    } else {
                                        meta.destination.clone()
                                    };
                                    let full_title = if !separate {
                                        meta.title.clone()
                                    } else {
                                        format!("{} → {}", meta.title, meta.destination)
                                    };
                                    let number_str = format!("{:02}", meta.number);
                                    let state_word = match meta.card_state {
                                        NodeCardState::Failed => ng::stage2::STATUS_PREFIX_FAILED.to_string(),
                                        NodeCardState::ConsentRequired => ng::REVIEW_NEEDED.to_string(),
                                        _ if meta.attention.is_some() => meta.face().1,
                                        _ if !meta.enabled => state_word,
                                        _ => String::new(),
                                    };
                                    let aria = format!("{number_str}  {full_title} ({state_word})");
                                    let detail = is_selected || is_highlighted;
                                    let selected = if is_selected { ng::SEARCH_SELECTED.to_string() } else { String::new() };
                                    let detail_h = if detail { theme.typography.description + 8. } else { 0. };
                                    let display_title = if separate { format!("{} → {short}", meta.title) } else { meta.title.clone() };
                                    let palette = theme.palette;
                                    let body_sz = theme.typography.body;
                                    let desc_sz = theme.typography.description;
                                    let enabled = meta.enabled;

                                    let resp = ui.key(("ng-search-row", meta.id.as_str()), |ui| {
                                        let r = ui
                                            .canvas(Sizing::FILL, row_height + detail_h)
                                            .keys(&ROW_KEYS)
                                            .aria_role(Role::Button)
                                            .aria_label(&aria)
                                            .paint(move |p| {
                                                let (w, h) = p.size();
                                                if p.response().focused() {
                                                    p.rounded(cpui::Rect::new(0., 0., w, h), 5., palette.focus);
                                                    p.rounded(cpui::Rect::new(2., 2., w - 4., h - 4.), 4., palette.surface_elevated);
                                                }
                                                if p.response().pressed() || p.response().hovered() {
                                                    p.rounded(cpui::Rect::new(0., 0., w, h), 5.,
                                                        if p.response().pressed() { palette.primary_active } else { palette.secondary_hover });
                                                } else if is_selected || is_highlighted {
                                                    p.rect(
                                                        cpui::Rect::new(0.0, 0.0, w, h),
                                                        palette.primary.alpha(if is_selected { 0.24 } else { 0.14 }),
                                                    );
                                                }
                                                let num_font = Font::ui(desc_sz).weight(FontWeight::MEDIUM);
                                                let title_font = Font::ui(body_sz).weight(if is_selected {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::NORMAL
                                                });
                                                let state_font = Font::ui(desc_sz);

                                                if detail {
                                                    segal_cpui::item_list::list_detail(p, state_font, &full_title, row_height - 2., palette.secondary_text);
                                                }
                                                let h = row_height;
                                                let selected_w = p.measure(state_font, &selected);
                                                if is_selected {
                                                    p.text(state_font, (w - selected_w - 8., (h - desc_sz) * 0.5), &selected, palette.secondary_text);
                                                }
                                                let state_word = fit_single_line(p, state_font, &state_word, (w * 0.32).max(20.));
                                                let state_w = p.measure(state_font, &state_word).ceil();
                                                let pill_w = state_w + 14.0;
                                                let pill_h = 20.0 * scale.max(1.);
                                                let pill_x = (w - selected_w - 10.0 - pill_w).max(80.0);
                                                let pill_y = (h - pill_h) * 0.5;
                                                if !state_word.is_empty() {
                                                    p.rounded(cpui::Rect::new(pill_x, pill_y, pill_w, pill_h), pill_h / 2., palette.secondary_hover);
                                                }
                                                let pill_fg = if enabled {
                                                    palette.text
                                                } else {
                                                    palette.secondary_text
                                                };
                                                p.text(
                                                    state_font,
                                                    (pill_x + 7.0, pill_y + (pill_h - desc_sz) * 0.5 - 1.0),
                                                    &state_word,
                                                    pill_fg,
                                                );

                                                let num_y = (h - desc_sz) * 0.5 - 1.0;
                                                p.text(num_font, (10.0, num_y), &number_str, palette.secondary_text);

                                                let title_x = 18.0 + p.measure(num_font, &number_str).ceil();
                                                let max_title_w = (pill_x - title_x - 8.0).max(24.0);
                                                let fitted = if separate && p.measure(title_font,&display_title) > max_title_w {
                                                    let divider = " → ";
                                                    let space = max_title_w - p.measure(title_font,divider);
                                                    let target = fit_single_line(p,title_font,&short,space * 0.36);
                                                    let name = fit_single_line(p,title_font,&meta.title,space - p.measure(title_font,&target));
                                                    if target.is_empty() || target == "…" || name == "…" || name.is_empty() {
                                                        fit_single_line(p,title_font,&meta.title,max_title_w)
                                                    } else {
                                                        format!("{name}{divider}{target}")
                                                    }
                                                } else {
                                                    fit_single_line(p, title_font, &display_title, max_title_w)
                                                };
                                                let title_y = (h - body_sz) * 0.5 - 1.0;
                                                p.text(
                                                    title_font,
                                                    (title_x, title_y),
                                                    &fitted,
                                                    if enabled { palette.text } else { palette.secondary_text },
                                                );
                                            });
                                        r
                                    });
                                    segal_cpui::tooltip(ui, theme, &resp, &aria);
                                    if resp.focused() {
                                        focused_row = Some(resp);
                                    }
                                    let activated = resp.clicked()
                                        || (resp.focused()
                                            && (ui.take_key(CpuiKey::Enter) || ui.take_key(CpuiKey::Space)));
                                    if activated {
                                        candidate = Some((idx, resp));
                                    } else if is_highlighted {
                                        highlighted_row = Some(resp);
                                    }
                                }
                            });
                    });
                    // CPUI reports the previous paint. A changed query has no painted
                    // match yet, and the drawer can clip the scroll viewport itself.
                    let view = area.rect();
                    let fully_visible = |row: cpui::Rect| {
                        !field.changed() && row.w > 0. && row.h > 0.
                            && row.y >= view.y.max(rect.y)
                            && row.y + row.h <= (view.y + view.h).min(rect.y + rect.h)
                    };
                    if let Some((idx, row)) = candidate {
                        if !resized && fully_visible(row.rect()) {
                            self.highlight = idx;
                            action = Some(SearchAction::JumpToNode(matches[idx].id.clone()));
                        } else {
                            ui.scroll_into_view(&row);
                        }
                    } else if let Some(row) = highlighted_row {
                        visible = fully_visible(row.rect());
                        if field.submitted() && !visible {
                            ui.scroll_into_view(&row);
                        }
                    }
                    if resized || field.changed() || (field.focused() && self.highlight != previous) {
                        // Account for expanded full names without assuming a fixed row height.
                        if let Some(row) = focused_row.or(highlighted_row) {
                            ui.scroll_into_view(&row);
                        }
                    }
                }

                // Resolve Enter after edits, navigation and explicit row/Close actions.
                let pending = self.pending_jump.take();
                if rect.h >= 250. * scale {
                    ui.column().w_fill().h(1.).bg(theme.palette.border).children(|_| {});
                    segal_cpui::view!(ui, theme, {
                        <row class="w-full gap-xs items-center flex-wrap">
                            {
                                for (key, label) in [("↑↓", ng::SEARCH_MOVE), ("Enter", ng::OPEN_ACTION), ("Esc", ng::INSPECTOR_CLOSE)] {
                                    ui.kbd(key);
                                    segal_cpui::view!(ui, theme, {
                                        <text class="text-description text-secondary">{label.to_string()}</text>
                                    });
                                }
                            }
                        </row>
                    });
                }
                if action.is_none() && ui.input().preedit.is_empty()
                    && let Some(target) = matches.get(self.highlight)
                {
                    // Tab moves focus after this pass.
                    let pending_valid = field.focused() && !field.changed() && !ui.input().keys.contains(&CpuiKey::Tab)
                        && pending.as_ref().is_some_and(|jump| {
                            jump.highlight == self.highlight && jump.query == self.query && jump.target == target.id
                        });
                    if field.submitted() || pending_valid {
                        // CPUI may lay out the panel several times in a single frame.
                        let now = ui.elapsed();
                        if moved || reflow || pending.is_some_and(|jump| resized || jump.deferred_at == now) {
                            self.pending_jump = Some(PendingJump {
                                deferred_at: now,
                                query: self.query.clone(),
                                highlight: self.highlight,
                                target: target.id.clone(),
                            });
                            ui.request_repaint();
                        } else if visible {
                            action = Some(SearchAction::JumpToNode(target.id.clone()));
                        }
                    }
                }
            }));

        action
    }
}

fn fit_single_line(p: &mut cpui::Painter<'_>, font: Font, text: &str, max_width: f32) -> String {
    segal_cpui::middle_ellipsis(text, max_width, |v| p.measure(font, v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use astarot_core::config::secrets::MemoryStore;
    use astarot_core::config::{Config, Environment, Platform as CorePlatform};

    fn sample_project() -> Project {
        let dir = tempfile::tempdir().unwrap();
        let env = Environment {
            version: "0.10.0-test".into(),
            state_dir: dir.path().to_path_buf(),
            app_dir: dir.path().to_path_buf(),
            data_dir: dir.path().to_path_buf(),
            platform: CorePlatform::Linux,
            compute_devices: vec![Environment::cpu_device()],
            devices: None,
            websocket_token: None,
        };
        let config = Config::open_with(env, MemoryStore::new());
        Project::from_config(&config)
    }

    #[test]
    fn same_named_sources_lead_with_their_inputs_or_a_distinct_id() {
        let mut project = sample_project();
        let ids = ["asr.mic", "asr.speaker"];
        let titles = distinct_titles(&project, ids.into_iter());
        assert_ne!(titles["asr.mic"], titles["asr.speaker"]);
        assert!(titles["asr.mic"].contains(" → "));
        project.graph.edges.clear();
        let titles = distinct_titles(&project, ids.into_iter());
        assert!(titles["asr.mic"].starts_with("asr.mic"));
        assert!(titles["asr.speaker"].starts_with("asr.speaker"));
    }

    #[test]
    fn a_card_has_words_only_for_what_is_to_be_done_awaited_or_sent_to_others() {
        let _lang = astarot_i18n::testing::use_language("en");
        let project = sample_project();
        let mut cards = build_node_catalog(&project);
        let chat = cards.iter().position(|m| m.kind == "core.chatbox").unwrap();
        assert!(cards[chat].attention.is_some());
        let m = &mut cards[0];
        m.attention = None;
        for state in [NodeCardState::SelfOff, NodeCardState::StoppedByWorkflow, NodeCardState::EmergencyStopped] {
            m.card_state = state;
            assert_eq!(m.face(), (ItemMark::Off, String::new()), "the switch and the mark tell it");
            assert!(super::super::canvas::node_aria_label(m, false).contains(&m.status_line), "assistive technology has it in words");
        }
        m.attention = Some("reason".into());
        assert_eq!(m.face(), (ItemMark::Attention, "reason".into()));
        m.card_state = NodeCardState::Failed;
        assert_eq!(m.face(), (ItemMark::Failed, "reason".into()));
        m.attention = None;
        for (state, words) in [
            (NodeCardState::Starting, ng::stage2::STATUS_PREFIX_STARTING),
            (NodeCardState::Failed, ng::stage2::STATUS_PREFIX_FAILED),
            (NodeCardState::ConsentRequired, ng::RESTORE_CARD),
            (NodeCardState::InputDisconnected, ng::stage2::STATUS_PREFIX_DISCONNECTED),
            (NodeCardState::StoppedBySafeMode, ng::stage2::STATUS_PREFIX_SAFE_MODE),
        ] {
            m.card_state = state;
            assert_eq!(m.face(), (state.mark(), words.to_string()));
        }
        m.card_state = NodeCardState::Running;
        assert_eq!(m.face(), (ItemMark::Running, String::new()));
        cards[chat].card_state = NodeCardState::Running;
        assert_eq!(cards[chat].face(), (ItemMark::Running, ng::sidebar::CHAT.to_string()), "who gets it");

        let mut cfg = NodeConfigSummary { populated: true, ..Default::default() };
        assert_eq!(super::super::catalog::missing_setup("core.asr.speechcpp", &cfg), Some(ng::stage2::SUMMARY_MODEL_UNSET));
        cfg.asr_model = "hear.gguf".into();
        assert_eq!(super::super::catalog::missing_setup("core.asr.speechcpp", &cfg), None);
    }

    #[test]
    fn a_card_never_says_what_is_chosen_outside_its_settings() {
        let _lang = astarot_i18n::testing::use_language("en");
        let project = sample_project();
        let empty = BTreeSet::new();
        let all: BTreeSet<String> = project.graph.nodes.iter().map(|node| node.id.clone()).collect();
        for live in [&empty, &all] {
            for card in build_node_catalog_with_state(&project, &project.config_summary, false, &empty, live) {
                let (_, words) = card.face();
                for (name, value) in &card.values {
                    let missing = super::super::catalog::missing_setup(&card.kind, &project.config_summary).map(|key| key.to_string());
                    assert!(missing.as_ref() == Some(value) || !words.contains(value.as_str()), "{}: {name} in {words:?}", card.kind);
                }
            }
        }
    }

    #[test]
    fn search_finds_translation_nodes_with_nfkc_and_separates_by_destination() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let project = sample_project();
        let catalog = build_node_catalog(&project);
        // Full-width "Ｔｅｍｐｅｒａｔｕｒｅ" matches translation nodes via NFKC folding.
        let found = filter_catalog(&catalog, "Ｔｅｍｐｅｒａｔｕｒｅ");
        assert_eq!(found.len(), 2);
        assert!(found.iter().any(|m| m.id == "tx.send"));
        assert!(found.iter().any(|m| m.id == "tx.receive"));
        // Empty query preserves logical order starting with in.mic.
        let all = filter_catalog(&catalog, "");
        assert_eq!(all.first().map(|m| m.id.as_str()), Some("in.mic"));
    }

    #[test]
    fn search_requires_a_visible_result_before_submit() {
        use cpui::{App, Context, Key, Offscreen};
        let _lang = astarot_i18n::testing::use_language("ja");
        let project = sample_project();
        let catalog = build_node_catalog(&project);
        let theme = SegalTheme::lilac();
        struct Host {
            panel: SearchPanel,
            catalog: Vec<NodeMeta>,
            theme: SegalTheme,
            last_action: Option<SearchAction>,
        }
        impl App for Host {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                if let Some(a) = self.panel.show(ui, &self.theme, &self.catalog, None) {
                    self.last_action = Some(a);
                }
            }
        }
        let mut host = Host { panel: SearchPanel::default(), catalog, theme, last_action: None };
        host.panel.request_focus();
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(420.0, 400.0, 1.0).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        let mut clipped = Offscreen::new(420., 72., 1.).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut clipped, &mut host);
        }
        ctx.input.keys.push(Key::Enter);
        let _ = ctx.frame(&mut clipped, &mut host);
        assert_eq!(host.last_action, None, "Enter must not choose a clipped row");
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        // Send text insertion and Enter in the SAME frame.
        ctx.input.text = "翻訳".into();
        ctx.input.keys.push(Key::Enter);
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.last_action, None, "a new match has not been painted yet");
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        assert_eq!(host.last_action, None, "painting the new match must not replay Enter");
        ctx.input.keys.push(Key::Enter);
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(
            host.last_action,
            Some(SearchAction::JumpToNode("tx.send".into())),
            "Enter on the visible match must jump to the first filtered translation node, not in.mic"
        );
    }
    struct ResizeHost {
        panel: SearchPanel,
        catalog: Vec<NodeMeta>,
        width: f32,
        height: f32,
        action: Option<SearchAction>,
    }
    impl cpui::App for ResizeHost {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let rect = cpui::Rect::new(0., 0., self.width, self.height);
            ui.column().w(rect.w).h(rect.h).children(|ui| {
                if let Some(action) = self.panel.show_in_rect(ui, &SegalTheme::lilac(), &self.catalog, None, rect) {
                    self.action = Some(action);
                }
            });
        }
    }

    fn focused_search() -> (ResizeHost, cpui::Context, cpui::Offscreen) {
        let mut host = ResizeHost {
            panel: SearchPanel::default(),
            catalog: build_node_catalog(&sample_project()),
            width: 398.,
            height: 320.,
            action: None,
        };
        host.panel.request_focus();
        let mut ctx = cpui::Context::new(SegalTheme::lilac().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = cpui::Offscreen::new(540., 360., 1.).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut host);
        }
        (host, ctx, target)
    }

    #[test]
    fn one_pixel_height_change_submits_immediately() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (mut host, mut ctx, mut target) = focused_search();
        host.height = 321.;
        ctx.input.push_key(cpui::Key::Enter);
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.action.take(), Some(SearchAction::JumpToNode("in.mic".into())));
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.action, None);
    }

    #[test]
    fn reflow_submits_once_on_the_first_stable_frame() {
        let _lang = astarot_i18n::testing::use_language("ja");
        for repeat in [false, true] {
            let (mut host, mut ctx, mut target) = focused_search();
            host.width = 280.;
            ctx.input.text = "翻訳".into();
            ctx.input.push_key(cpui::Key::Enter);
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(host.action, None);
            host.width = 540.;
            host.height = 128.;
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(host.action, None);
            if repeat {
                ctx.input.push_key(cpui::Key::Enter);
            }
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(host.action.take(), Some(SearchAction::JumpToNode("tx.send".into())));
            let tree = ctx.accessibility();
            let number = host.catalog.iter().find(|node| node.id == "tx.send").unwrap().number;
            let prefix = format!("{number:02} ");
            let first = tree.nodes.iter().find_map(|(_, n)| {
                (n.role() == Role::Button && n.label()?.starts_with(&prefix)).then(|| n.bounds()).flatten()
            }).expect("filtered translation result on the frame that jumped");
            let field = tree.nodes.iter().find_map(|(_, n)| {
                (n.role() == Role::TextInput).then(|| n.bounds()).flatten()
            }).unwrap();
            assert!(first.y0 >= field.y1 && first.y1 <= f64::from(host.height) && first.height() > 0., "{first:?}");
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(host.action, None);
        }
    }

    #[test]
    fn deferred_enter_does_not_jump_to_a_clipped_result() {
        let _lang = astarot_i18n::testing::use_language("en");
        let (mut host, mut ctx, mut target) = focused_search();
        host.width = 540.;
        host.height = 48.;
        ctx.input.push_key(cpui::Key::Enter);
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.action, None);
        let tree = ctx.accessibility();
        let row = tree.nodes.iter().find_map(|(_, node)| {
            (node.role() == Role::Button && node.label()?.starts_with("01 ")).then(|| node.bounds()).flatten()
        });
        // CPUI clips accessibility bounds to the viewport. Only a fragment of the row fits.
        let (_, _, row_height, _) = host.panel.result_layout.expect("result layout");
        assert!(row.is_none_or(|r| r.height() < f64::from(row_height)), "{row:?}");
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.action, None);
        // Making the row visible later must not replay a cancelled submission.
        host.height = 128.;
        let _ = ctx.frame(&mut target, &mut host);
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.action, None);
        ctx.input.push_key(cpui::Key::Enter);
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.action, Some(SearchAction::JumpToNode("in.mic".into())));
    }

    #[test]
    fn reflow_discards_an_obsolete_submission() {
        use cpui::Key;
        let _lang = astarot_i18n::testing::use_language("en");
        for change in ["query", "row", "target", "preedit", "escape", "reopen", "tab"] {
            let (mut host, mut ctx, mut target) = focused_search();
            host.width = 280.;
            ctx.input.push_key(Key::Enter);
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(host.action, None);
            match change {
                "query" => ctx.input.text = "mic".into(),
                "row" => ctx.input.push_key(Key::Down),
                "target" => { host.catalog.remove(0); }
                "preedit" => ctx.input.preedit = "み".into(),
                "escape" => ctx.input.push_key(Key::Escape),
                "reopen" => host.panel.request_focus(),
                "tab" => ctx.input.push_key(Key::Tab),
                _ => unreachable!(),
            }
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(host.action.take(), (change == "escape").then_some(SearchAction::Close), "{change}");
            ctx.input.preedit.clear();
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(host.action, None, "{change}");
        }
    }

    #[test]
    fn resizing_reveals_the_focused_result_after_tab() {
        use cpui::{Context, Key, Offscreen, accesskit::Role};
        let _lang = astarot_i18n::testing::use_language("en");
        let mut host = ResizeHost {
            panel: SearchPanel::default(), catalog: build_node_catalog(&sample_project()),
            width: 540., height: 320., action: None,
        };
        host.panel.request_focus();
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(540., 360., 1.).unwrap();
        for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
        for _ in 0..8 {
            ctx.input.push_key(Key::Tab);
            let _ = ctx.frame(&mut target, &mut host);
        }
        let tree = ctx.accessibility();
        let focus = tree.focus;
        let label = tree.nodes.iter().find(|(id, _)| *id == focus).unwrap().1.label().unwrap().to_owned();
        assert!(label.starts_with("08 "), "{label}");
        assert_eq!(host.panel.highlight, 0);
        host.height = 128.;
        for _ in 0..4 { let _ = ctx.frame(&mut target, &mut host); }
        let tree = ctx.accessibility();
        let row = &tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap().1;
        assert_eq!(row.role(), Role::Button);
        assert_eq!(row.label(), Some(label.as_str()));
        let bounds = row.bounds().unwrap();
        assert!(bounds.y0 >= 26. && bounds.y1 <= 128., "{bounds:?}");
    }

    #[test]
    fn resizing_reveals_the_highlight_without_moving_it_or_submitting_stale_bounds() {
        use cpui::{Context, Key, Offscreen, accesskit::Role};
        let _lang = astarot_i18n::testing::use_language("en");
        let mut host = ResizeHost {
            panel: SearchPanel::default(), catalog: build_node_catalog(&sample_project()),
            width: 540., height: 128., action: None,
        };
        host.panel.request_focus();
        let mut ctx = Context::new(SegalTheme::lilac().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(540., 360., 1.).unwrap();
        for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
        for _ in 0..10 {
            ctx.input.push_key(Key::Down);
            let _ = ctx.frame(&mut target, &mut host);
        }
        assert_eq!(host.panel.highlight, 10);
        for height in [320., 128.] {
            host.height = height;
            ctx.input.push_key(Key::Enter);
            let _ = ctx.frame(&mut target, &mut host);
            assert!(host.action.is_none());
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(host.action.take(), Some(SearchAction::JumpToNode(host.catalog[10].id.clone())));
            let assert_visible = |ctx: &Context| {
                let tree = ctx.accessibility();
                let bounds = tree.nodes.iter().find_map(|(_, n)| {
                    (n.role() == Role::Button && n.label()?.starts_with("11 ")).then(|| n.bounds()).flatten()
                }).expect("highlighted result");
                let field = tree.nodes.iter().find_map(|(_, n)| {
                    (n.role() == Role::TextInput).then(|| n.bounds()).flatten()
                }).expect("search input");
                assert!(bounds.y0 >= field.y1.max(30.) && bounds.y1 <= f64::from(height), "{bounds:?} in {height}");
            };
            assert_visible(&ctx); // The frame that emitted the jump.
            for _ in 0..2 { let _ = ctx.frame(&mut target, &mut host); }
            assert_eq!(host.action, None);
            assert_eq!(host.panel.highlight, 10);
            assert_visible(&ctx);
            ctx.input.push_key(Key::Enter);
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(host.action.take(), Some(SearchAction::JumpToNode(host.catalog[10].id.clone())));
        }

        host.height = 320.;
        for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
        host.height = 321.;
        ctx.input.push_key(Key::Enter);
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.action.take(), Some(SearchAction::JumpToNode(host.catalog[10].id.clone())));

        ctx.input.text = "abcde".into();
        let _ = ctx.frame(&mut target, &mut host);
        ctx.input.push_key(Key::Left);
        let _ = ctx.frame(&mut target, &mut host);
        host.height = 128.;
        for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
        ctx.input.text = "X".into();
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.panel.query, "abcdXe");
        ctx.input.shift = true;
        ctx.input.push_key(Key::Left);
        let _ = ctx.frame(&mut target, &mut host);
        ctx.input.shift = false;
        host.height = 320.;
        for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
        ctx.input.text = "Y".into();
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.panel.query, "abcdYe");
        host.height = 128.;
        for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
        ctx.input.push_key(Key::Undo);
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.panel.query, "abcdXe");
        host.height = 320.;
        for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
        ctx.input.push_key(Key::Redo);
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.panel.query, "abcdYe");

        for _ in 0..8 {
            ctx.input.push_key(Key::Tab);
            let _ = ctx.frame(&mut target, &mut host);
            let tree = ctx.accessibility();
            if tree.nodes.iter().any(|(id, n)| *id == tree.focus && n.label() == Some(&ng::INSPECTOR_CLOSE.to_string())) {
                break;
            }
        }
        for height in [320., 128., 320.] {
            host.height = height;
            for _ in 0..3 { let _ = ctx.frame(&mut target, &mut host); }
            let tree = ctx.accessibility();
            assert!(tree.nodes.iter().any(|(id, n)| *id == tree.focus && n.label() == Some(&ng::INSPECTOR_CLOSE.to_string())), "close at {height}");
        }
        ctx.input.push_key(Key::Enter);
        let _ = ctx.frame(&mut target, &mut host);
        assert_eq!(host.action, Some(SearchAction::Close));
        for height in [128., 320.] {
            host.height = height;
            host.action = None;
            ctx.input.push_key(Key::Enter);
            let _ = ctx.frame(&mut target, &mut host);
            assert_eq!(host.action, Some(SearchAction::Close), "Enter during resize to {height}");
        }
    }

}
