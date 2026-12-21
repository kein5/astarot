//! Workflow navigation. Selection never changes the applied project or its live routes.
use super::*;
use card_frame::{CardIconGlyph, draw_kind_icon, fit_text_width};
use cpui::{Font, Sizing, accesskit::Role};
use ng::sidebar as words;

#[derive(Debug, Default, PartialEq)]
enum Page {
    #[default]
    Graph,
    List,
    Resources,
    Audience,
}

#[derive(Debug, Default)]
pub(super) struct Sidebar {
    page: Page,
    pub(super) open: Option<u64>,
    pub(super) unconfirmed: bool,
    offline: bool,
    memory: Option<(u64, Option<u64>)>,
    focus: Option<u64>,
    last_selected: Option<u64>,
    row_focus: Option<u64>,
    compact: bool,
    return_plus: bool,
}

fn memory_label(memory: Option<(u64, Option<u64>)>, compact: bool) -> (String, bool) {
    let gib = |n: u64| n as f64 / 1073741824.0;
    match memory {
        None if compact => ("—".into(), false),
        None => (words::UNAVAILABLE.to_string(), false),
        Some((used, limit)) => {
            let over = limit.is_some_and(|max| used > max);
            let label = match limit {
                Some(max) if !compact => format!("{:.1} / {:.1} GiB", gib(used), gib(max)),
                _ => format!("{:.1} GiB", gib(used)),
            };
            (label, over)
        }
    }
}

impl NodeGraphViewState {
    pub(crate) fn sidebar_memory(&mut self, memory: Option<(u64, Option<u64>)>, online: bool) {
        self.sidebar.memory = if online { memory } else { None };
        self.sidebar.offline = !online;
    }

    pub(super) fn render_sidebar(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        compact: bool,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let t = cx.theme;
        let width = if compact {
            70.
        } else if cx.width < RIGHT_DRAWER_BREAKPOINT {
            230.
        } else {
            270.
        };
        let short = cx.height < 380.;
        // With large type or several warnings even a zero-height list cannot make
        // room for the stop controls. Scroll navigation and keep the exits pinned.
        let scale = (t.ui_scaling_percent as f32 / 100.).max(1.);
        let alert = self.sidebar.unconfirmed
            || cx.projects.last_stop.is_some_and(|(_, ok)| !ok)
            || self.sidebar.offline
            || cx
                .audience
                .active_routes
                .contains(&words::UNCERTAIN.to_string());
        let reserved = 310.
            + if alert { 80. } else { 0. }
            + if cx.audience.recording_files.is_some() {
                72.
            } else {
                0.
            };
        let tight = cx.height < reserved * scale;
        let changed = self.sidebar.compact != compact;
        self.sidebar.compact = compact;
        if changed && !compact && self.sidebar.page == Page::List {
            self.sidebar.page = Page::Graph;
        }
        ui.column()
            .w(width)
            .h(cx.height)
            .bg(t.palette.rail)
            .px(if compact { 5. } else { 10. })
            .py(if short {
                2.
            } else if compact {
                5.
            } else {
                10.
            })
            .gap(if short { 1. } else { 4. })
            .children(|ui| {
                let navigation = |ui: &mut Ui<'_>| {
                    if !short && !tight {
                        // i18n-exempt: ASTAROT brand and its initial on the compact rail.
                        ui.text(if compact { "A" } else { "ASTAROT" })
                            .font_weight(FontWeight::BOLD)
                            .text_size(17.)
                            .text_color(t.palette.primary);
                    }
                    if compact {
                        let list = ui
                            .button(tr!(words::LIST))
                            .small()
                            .outline()
                            .w_fill()
                            .aria_label(tr!(words::WORKFLOWS))
                            .response();
                        if changed && self.sidebar.row_focus.is_some() && !blocked {
                            ui.focus(&list);
                        }
                        if list.clicked() && !blocked {
                            self.sidebar.page = Page::List;
                            self.sidebar.focus = Some(self.current_plan_id);
                        }
                        if !tight {
                            ui.column().h_fill().children(|_| {});
                        }
                    } else {
                        if changed && !blocked {
                            self.sidebar.focus = self.sidebar.row_focus.take();
                        }
                        ui.row().w_fill().items_center().children(|ui| {
                            ui.text(tr!(words::WORKFLOWS))
                                .when(tight, |heading| {
                                    heading.text_size(t.typography.description.max(12.))
                                })
                                .w_fill()
                                .font_weight(FontWeight::SEMIBOLD);
                            self.plus(ui, cx, blocked);
                        });
                        if tight {
                            ui.column()
                                .w_fill()
                                .h(104. * scale)
                                .children(|ui| self.workflow_list(ui, cx, blocked, actions));
                        } else {
                            self.workflow_list(ui, cx, blocked, actions);
                        }
                    }
                    if compact {
                        self.plus(ui, cx, blocked);
                    }
                    self.resources_button(ui, t, compact, blocked);
                    if ui
                        .button(tr!(words::SETTINGS))
                        .small()
                        .outline()
                        .w_fill()
                        .aria_label(tr!(ng::COMMON_SETTINGS))
                        .response()
                        .clicked()
                        && !blocked
                    {
                        actions.push(NodeGraphAction::OpenCommonSettings(Some(
                            PageId::Appearance,
                        )));
                    }
                };
                if tight {
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(4.).children(navigation);
                    });
                    self.audience(ui, cx, true);
                } else {
                    let mut navigation = navigation;
                    navigation(ui);
                    self.audience(ui, cx, compact);
                }
                if let Some(id) = cx.audience.recording_files {
                    if ui
                        .button(tr!(flow_text::FILE_STOP))
                        .small()
                        .outline()
                        .w_fill()
                        .response()
                        .clicked()
                        && !blocked
                    {
                        actions.push(NodeGraphAction::StopFiles(id));
                    }
                }
                let label = if compact {
                    words::STOP
                } else {
                    words::EMERGENCY
                };
                let mut stop_theme = danger_theme(&ui.theme(), t);
                stop_theme.control_height = 44.;
                stop_theme.accent = t.palette.state_failed;
                let stop = ui.with_theme(stop_theme, |ui| {
                    ui.button(label.to_string())
                        .primary()
                        .w_fill()
                        .aria_label(tr!(flow_text::STOP_ALL))
                        .disabled(cx.projects.stopping || self.sidebar.offline)
                        .response()
                });
                if stop.clicked() && !cx.projects.stopping && !self.sidebar.offline && !blocked {
                    self.request_stop(cx, actions);
                }
            });
    }

    fn resources_button(
        &mut self,
        ui: &mut Ui<'_>,
        theme: &SegalTheme,
        compact: bool,
        blocked: bool,
    ) {
        let (usage, over) = memory_label(self.sidebar.memory, compact);
        let palette = theme.palette;
        let size = theme.typography.description.max(12.);
        let stacked = compact || size > 12.;
        let height = if stacked { size * 2.5 + 10. } else { 32. };
        let label = if compact {
            words::GPU
        } else {
            words::RESOURCES
        }
        .to_string();
        let hint = format!("{} {usage}", words::RESOURCES);
        let button = ui
            .canvas(Sizing::FILL, height)
            .keys(&[Key::Enter, Key::Space])
            .aria_role(Role::Button)
            .aria_label(&hint)
            .paint(move |p| {
                let (w, h) = p.size();
                let focused = p.response().focused();
                let edge = if focused { 2. } else { 1. };
                p.rounded(
                    Rect::new(0., 0., w, h),
                    6.,
                    if focused {
                        palette.focus
                    } else {
                        palette.field_border
                    },
                );
                p.rounded(
                    Rect::new(edge, edge, w - 2. * edge, h - 2. * edge),
                    5.,
                    if p.response().hovered() {
                        palette.secondary_hover
                    } else {
                        palette.rail
                    },
                );
                let pad = if compact { 3. } else { 9. };
                let font = Font::mono(size);
                let mut value = usage.as_str();
                if compact && p.measure(font, value) > w - 2. * pad {
                    value = value.trim_end_matches(" GiB");
                }
                let value = fit_text_width(p, font, value, w - 2. * pad);
                let right = w - pad - p.measure(font, &value);
                let y = (h - size * 1.4) / 2.;
                let title = Font::ui(size);
                let x = if compact {
                    (w - p.measure(title, &label)) / 2.
                } else {
                    pad
                };
                p.text(
                    title,
                    (x, if stacked { 2. } else { y }),
                    label,
                    palette.text,
                );
                p.text(
                    font,
                    (right, if stacked { h - size * 1.4 - 2. } else { y }),
                    value,
                    if over {
                        palette.state_warning
                    } else {
                        palette.secondary_text
                    },
                );
            });
        ui.tooltip(&button, &hint);
        if !blocked
            && (button.clicked()
                || button.focused()
                    && ui.input().preedit.is_empty()
                    && (ui.take_key(Key::Enter) || ui.take_key(Key::Space)))
        {
            self.sidebar.page = Page::Resources;
        }
    }

    pub(super) fn close_sidebar_page(&mut self) {
        self.sidebar.page = Page::Graph;
    }

    fn plus(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, blocked: bool) {
        let add = ui
            .button("＋")
            .small()
            .outline()
            .aria_label(tr!(ng::stage2::NEW_WORKFLOW))
            .disabled(cx.projects.busy)
            .response();
        if self.sidebar.return_plus && !blocked {
            ui.focus(&add);
            self.sidebar.return_plus = false;
        }
        if add.clicked() && !blocked && !cx.projects.busy {
            self.template_dialog.open_dialog();
            self.sidebar.return_plus = true;
        }
    }

    fn workflow_list(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) {
        let t = cx.theme;
        let palette = t.palette;
        let scale = (t.ui_scaling_percent as f32 / 100.).max(1.);
        let row_height = 52. * scale;
        let projects = cx.projects;
        let active = projects.active.as_ref().unwrap_or(&projects.default);
        let live = compute_live_node_ids(active, cx.audience);
        let mut rows = vec![(0, &projects.default)];
        rows.extend(projects.saved.iter().map(|p| (p.id, p)));
        let missing = self.missing_draft_ids(projects);
        rows.extend(missing.iter().map(|&id| (id, &self.drafts[&id].project)));
        rows.extend(
            self.unsaved_order
                .iter()
                .filter_map(|id| self.drafts.get(id).map(|d| (*id, &d.project))),
        );
        let mut reveal = None;
        let mut focused = None;
        let mut next = None;
        let (_, area) = ui.scroll().fill().children_with_response(|ui| {
            ui.column().w_fill().children(|ui| {
                for (i, &(id, p)) in rows.iter().enumerate() {
                    let selected = id == self.current_plan_id;
                    let draft = self.drafts.get(&id).filter(|d| d.is_dirty());
                    let item = draft.map_or(p, |d| &d.project);
                    let name = if id == 0 {
                        words::DEFAULT_NAME.to_string()
                    } else {
                        match draft.and_then(|d| d.recovered_from.as_ref()) {
                            Some((_, source)) => tr!(flow_text::RECOVERED_DRAFT, source = source, name = &item.name).to_string(),
                            None => item.name.clone(),
                        }
                    };
                    let applied = id == projects.active.as_ref().map_or(0, |p| p.id);
                    let has_live_output = !self.sidebar.offline && applied && cx.audience.any_live();
                    let running = has_live_output && item == active;
                    let count = item.graph.nodes.len();
                    let detail = if missing.binary_search(&id).is_ok() {
                        words::MISSING_SOURCE.to_string()
                    } else if has_live_output && !running {
                        words::DIFFERENT.to_string()
                    } else if !item.unresolved.is_empty() {
                        ng::STATE_READ_ONLY.to_string()
                    } else if self.sidebar.offline
                        || (applied
                            && !running
                            && (self.sidebar.unconfirmed
                                || projects.last_stop.is_some_and(|(_, ok)| !ok)))
                    {
                        words::UNKNOWN_SHORT.to_string()
                    } else if running {
                        tr!(
                            words::LIVE,
                            live = live.len(),
                            count = active.graph.nodes.len()
                        )
                        .to_string()
                    } else {
                        tr!(words::OFF, count = count).to_string()
                    };
                    let title = if draft.is_some() || missing.binary_search(&id).is_ok() {
                        format!("{} · {name}", ng::STATE_DRAFT)
                    } else {
                        name
                    };
                    let aria = format!(
                        "{} {title} · {detail} {}",
                        i + 1,
                        if selected {
                            words::SELECTED.to_string()
                        } else {
                            String::new()
                        }
                    );
                    let resp = ui.key(("workflow", id), |ui| {
                        ui.canvas(Sizing::FILL, row_height)
                            .keys(&[Key::Enter, Key::Space, Key::Up, Key::Down])
                            .aria_role(Role::Button)
                            .aria_label(&aria)
                            .paint(move |p| {
                                let (w, h) = p.size();
                                if selected || p.response().hovered() || p.response().focused() {
                                    let bg = if selected {
                                        palette.primary.alpha(0.2)
                                    } else {
                                        palette.surface
                                    };
                                    if p.response().focused() {
                                        p.rounded(Rect::new(0., 0., w, h), 6., palette.focus);
                                    }
                                    p.rounded(
                                        Rect::new(2., 2., w - 4., h - 4.),
                                        5.,
                                        if p.response().focused() {
                                            palette.surface_elevated
                                        } else {
                                            bg
                                        },
                                    );
                                }
                                if selected {
                                    p.rounded(
                                        Rect::new(1., 10., 3., h - 20.),
                                        1.5,
                                        palette.primary,
                                    );
                                }
                                let dot = if running {
                                    cpui::Color::hex(0x5fcf8c)
                                } else {
                                    palette.field_border
                                };
                                if running {
                                    p.rounded(
                                        Rect::new(8., h / 2. - 8., 16., 16.),
                                        8.,
                                        dot.alpha(0.2),
                                    );
                                }
                                p.rounded(Rect::new(11.5, h / 2. - 4.5, 9., 9.), 4.5, dot);
                                let font = Font::ui(14. * scale).weight(FontWeight::SEMIBOLD);
                                let small = Font::ui(12. * scale);
                                let number = format!("{:02}", i + 1);
                                let x = w - 6. - p.measure(small, &number);
                                let text = fit_text_width(p, font, &title, x - 35.);
                                p.text(font, (29., 6. * scale), &text, palette.text);
                                p.text(small, (x, 7. * scale), number, palette.secondary_text);
                                let detail = fit_text_width(p, small, &detail, w - 35.);
                                p.text(small, (29., 28. * scale), &detail, palette.secondary_text);
                            })
                    });
                    ui.tooltip(&resp, &aria);
                    if selected && self.sidebar.last_selected != Some(id) {
                        reveal = Some(i);
                    }
                    if self.sidebar.focus == Some(id) && !blocked {
                        ui.focus(&resp);
                        reveal = Some(i);
                        self.sidebar.focus = None;
                    }
                    let keyboard = resp.focused() && !blocked && ui.input().preedit.is_empty();
                    if resp.focused() {
                        focused = Some(id);
                    }
                    if keyboard && ui.take_key(Key::Down) {
                        next = Some(rows[(i + 1).min(rows.len() - 1)].0);
                    }
                    if keyboard && ui.take_key(Key::Up) {
                        next = Some(rows[i.saturating_sub(1)].0);
                    }
                    if !blocked
                        && (resp.clicked()
                            || keyboard && (ui.take_key(Key::Enter) || ui.take_key(Key::Space)))
                    {
                        self.sidebar.open = Some(id);
                        self.sidebar.page = Page::Graph;
                    }
                }
                if rows.len() == 1 && !self.sidebar.offline && projects.problems.is_empty() {
                    ui.text(tr!(words::EMPTY))
                        .w_fill()
                        .text_size(13.)
                        .text_color(palette.secondary_text);
                }
                for problem in &projects.problems {
                    status_readout(ui, t, ReadoutTone::Warning, problem);
                }
                if !projects.problems.is_empty()
                    && ui.button(tr!(words::RETRY)).small().response().clicked()
                    && !blocked
                {
                    actions.push(NodeGraphAction::ReloadWorkflows);
                }
            });
        });
        self.sidebar.row_focus = focused;
        self.sidebar.last_selected = Some(self.sidebar.open.unwrap_or(self.current_plan_id));
        if let Some(i) = reveal {
            ui.set_scroll_offset(&area, row_height * i as f32);
        }
        if next.is_some() {
            self.sidebar.focus = next;
            ui.request_repaint();
        }
    }

    fn audience(&mut self, ui: &mut Ui<'_>, cx: &NodeGraphContext<'_>, compact: bool) {
        let t = cx.theme;
        let size = t.typography.description.max(12.);
        let a = cx.audience;
        let pending = self.stop_pending || cx.projects.stopping;
        let failed = self.sidebar.unconfirmed || cx.projects.last_stop.is_some_and(|(_, ok)| !ok);
        let message = if self.sidebar.offline {
            Some(words::UNKNOWN)
        } else if pending {
            Some(flow_text::STOPPING)
        } else if failed {
            Some(words::UNCONFIRMED)
        } else if self.has_stop_receipt() {
            Some(ng::EMERGENCY_STOPPED_BANNER)
        } else if a.recording_phrase {
            Some(flow_text::RECORDING_NOW)
        } else if !a.any_live() {
            Some(ng::LIVE_STRIP_IDLE)
        } else if a.active_routes.is_empty() && a.recording_files.is_none() {
            Some(words::UNKNOWN)
        } else {
            None
        };
        let tone = if failed || self.sidebar.offline || a.has_external_audience {
            t.palette.state_warning
        } else {
            t.palette.secondary_text
        };
        if !compact {
            ui.text(tr!(words::AUDIENCE))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(size * 13. / 12.);
        }
        if let Some(msg) = message {
            if compact {
                let short = if cx.width >= COMPACT_BREAKPOINT && msg == words::UNCONFIRMED {
                    words::STOP_UNCONFIRMED.to_string()
                } else if cx.width >= COMPACT_BREAKPOINT && msg == words::UNKNOWN {
                    words::UNKNOWN_SHORT.to_string()
                } else if msg == words::UNKNOWN || msg == words::UNCONFIRMED {
                    "!".into()
                } else if pending {
                    "…".into()
                } else if a.recording_phrase {
                    "●".into()
                } else {
                    "■".into()
                };
                if ui
                    .button(short)
                    .small()
                    .outline()
                    .w_fill()
                    .aria_label(msg.to_string())
                    .tooltip(msg)
                    .response()
                    .clicked()
                {
                    self.sidebar.page = Page::Audience;
                }
            } else {
                ui.text(msg.to_string())
                    .aria_role(Role::Status)
                    .aria_label(msg.to_string())
                    .w_fill()
                    .text_color(tone)
                    .text_size(size);
            }
        }
        if self.sidebar.offline {
            return;
        }
        let routes = |ui: &mut Ui<'_>| {
            for route in &a.active_routes {
                if *route == words::UNCERTAIN.to_string() {
                    if compact {
                        if ui
                            .button("!")
                            .small()
                            .outline()
                            .w_fill()
                            .aria_label(route)
                            .tooltip(route)
                            .response()
                            .clicked()
                        {
                            self.sidebar.page = Page::Audience;
                        }
                    } else {
                        ui.text(route)
                            .aria_role(Role::Status)
                            .aria_label(route)
                            .w_fill()
                            .text_size(size)
                            .text_color(tone);
                    }
                    continue;
                }
                let glyph = if *route == words::CHAT.to_string()
                    || *route == ng::LIVE_AUDIENCE_PUBLIC_CHATBOX.to_string()
                {
                    CardIconGlyph::Chatbox
                } else if *route == words::VOICE.to_string()
                    || *route == ng::LIVE_AUDIENCE_VIRTUAL_MIC.to_string()
                {
                    CardIconGlyph::VirtualMic
                } else if *route == words::CAPTIONS.to_string()
                    || *route == ng::LIVE_AUDIENCE_CAPTIONS.to_string()
                {
                    CardIconGlyph::Caption
                } else {
                    CardIconGlyph::SpeakerOut
                };
                ui.row()
                    .when(!compact, |row| row.w_fill())
                    .gap(4.)
                    .items_center()
                    .children(|ui| {
                        let icon = ui
                            .canvas(
                                if compact && cx.width < COMPACT_BREAKPOINT {
                                    56.
                                } else {
                                    24.
                                },
                                24.,
                            )
                            .aria_label(route)
                            .aria_role(if compact { Role::Button } else { Role::Status })
                            .keys(if compact {
                                &[Key::Enter, Key::Space]
                            } else {
                                &[]
                            })
                            .paint(move |p| {
                                draw_kind_icon(p, glyph, (p.size().0 / 2., 12.), tone);
                            });
                        if compact {
                            ui.tooltip(&icon, route);
                        }
                        if compact
                            && (icon.clicked()
                                || icon.focused()
                                    && ui.input().preedit.is_empty()
                                    && (ui.take_key(Key::Enter) || ui.take_key(Key::Space)))
                        {
                            self.sidebar.page = Page::Audience;
                        }
                        if !compact {
                            ui.text(route).w_fill().text_size(size).text_color(tone);
                        }
                    });
            }
        };
        if compact {
            ui.flow().w_fill().gap(2.).children(routes);
        } else {
            let mut routes = routes;
            routes(ui);
        }
        if a.recording_files.is_some() && !compact {
            ui.text(tr!(ng::LIVE_AUDIENCE_RECORDING)).text_size(size);
        }
    }

    pub(super) fn sidebar_page(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &NodeGraphContext<'_>,
        compact: bool,
        blocked: bool,
        actions: &mut Vec<NodeGraphAction>,
    ) -> bool {
        if self.sidebar.page == Page::Graph {
            return false;
        }
        ui.column().fill().gap(8.).children(|ui| {
            let back = ui
                .flow()
                .w_fill()
                .gap(cx.theme.spacing.small)
                .items_center()
                .children(|ui| {
                    let back = ui
                        .button(tr!(ng::BACK_TO_GRAPH))
                        .small()
                        .outline()
                        .response();
                    Self::voice_actions(ui, cx, actions);
                    back
                });
            if !blocked
                && (back.clicked() || ui.input().preedit.is_empty() && ui.take_key(Key::Escape))
            {
                self.sidebar.page = Page::Graph;
                return;
            }
            match self.sidebar.page {
                Page::Resources => {
                    ui.text(tr!(words::RESOURCES)).font_weight(FontWeight::BOLD);
                    ui.text(memory_label(self.sidebar.memory, false).0).mono();
                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().gap(8.).children(|ui| {
                            for line in &cx.projects.forecast {
                                ui.text(line).w_fill();
                            }
                        });
                    });
                }
                Page::List if compact => self.workflow_list(ui, cx, blocked, actions),
                Page::Audience => {
                    ui.scroll().fill().children(|ui| {
                        ui.column()
                            .w_fill()
                            .gap(4.)
                            .children(|ui| self.audience(ui, cx, false));
                    });
                }
                _ => {}
            }
        });
        true
    }
}

fn route_enabled(default: &Project, project: &Project, id: &str) -> bool {
    default.routes.get(id).on && project.routes.get(id).on
}

fn captions_live(default: &Project, project: &Project, listening: bool, ocr: bool) -> bool {
    (listening && route_enabled(default, project, "speaker_caption"))
        || (ocr && route_enabled(default, project, "ocr_caption"))
}

impl LiveAudienceSummary {
    /// Shared by the graph and the VR log. Always pass the applied project, never an editor draft.
    pub fn read(
        controller: &crate::RealtimeController,
        project: &Project,
        recording_files: Option<u64>,
    ) -> Self {
        use astarot_core::config::keys;
        let mut summary = Self {
            recording_files,
            ..Self::default()
        };
        let core = controller.backend().core();
        summary.recording_phrase = core.recording_phrase();
        // Running feature order from `Core::running_features`:
        // [translation, mic_input, listening, chat_reading, tts, rvc]
        let active = core.running_features();
        let mic_on = active[1];
        let listening_on = active[2];
        let ocr_on = active[3];
        let tts_on = active[4];
        let rvc_on = active[5];
        let send_to_chatbox = core.config().read(keys::SEND_MESSAGE_TO_VRC);
        let default = core.default_project();
        let enabled = |id: &str| route_enabled(&default, project, id);
        let mic_chatbox_route_on = enabled("mic_chatbox");
        summary.mic_live = mic_on;
        summary.translation_live = active[0];
        summary.talk_live = core.talk_ai_active();
        summary.manual_chat_live = core.manual_chat_active() && send_to_chatbox && enabled("chat_chatbox");
        let mic_chatbox_live = mic_on && send_to_chatbox && mic_chatbox_route_on;
        summary.mic_chatbox_live = mic_chatbox_live;
        summary.tts_live = tts_on;
        summary.rvc_live = rvc_on;
        if mic_chatbox_live || summary.manual_chat_live {
            summary.active_routes.push(words::CHAT.to_string());
            summary.has_external_audience = true;
        }
        if tts_on || rvc_on {
            let (virtual_mic, local) = core.voice_output_routes();
            if virtual_mic {
                summary.virtual_mic_live = true;
                summary.active_routes.push(words::VOICE.to_string());
                summary.has_external_audience = true;
            }
            if local {
                summary.local_speaker_live = true;
                summary.active_routes.push(words::SPEAKER.to_string());
            }
        }
        // A live processor with no confirmed output is not evidence of privacy.
        if ((tts_on || rvc_on) && !summary.local_speaker_live && !summary.virtual_mic_live)
            || summary.talk_live
            || (mic_on && !mic_chatbox_live)
        {
            summary.active_routes.push(words::UNCERTAIN.to_string());
            summary.has_external_audience = true;
        }
        summary.listening_live = listening_on;
        summary.ocr_live = ocr_on;
        if captions_live(&default, project, listening_on, ocr_on) {
            summary.active_routes.push(words::CAPTIONS.to_string());
        }
        summary
    }

    pub fn description(&self) -> String {
        let mut destinations = self.active_routes.clone();
        if self.recording_phrase {
            destinations.push(flow_text::RECORDING_NOW.to_string());
        }
        if self.recording_files.is_some() {
            destinations.push(ng::LIVE_AUDIENCE_RECORDING.to_string());
        }
        if destinations.is_empty() {
            return if self.any_live() {
                words::UNKNOWN.to_string()
            } else {
                ng::LIVE_STRIP_IDLE.to_string()
            };
        }
        destinations.join(&flow_text::LIST_SEPARATOR.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captions_require_a_running_source_and_both_route_switches() {
        let mut default = super::super::tests::sample_projects().default;
        let mut project = default.clone();
        for (route, listening) in [("speaker_caption", true), ("ocr_caption", false)] {
            for (live, saved) in [(false, true), (true, false), (true, true), (false, false)] {
                default.routes.get_mut(route).unwrap().on = live;
                project.routes.get_mut(route).unwrap().on = saved;
                assert_eq!(captions_live(&default, &project, listening, !listening), live && saved);
                assert!(!captions_live(&default, &project, false, false));
            }
        }
    }

    #[test]
    fn limits_and_missing_measurements_are_distinct_from_measured_zero() {
        let gib = 1 << 30;
        assert_ne!(
            memory_label(None, false),
            memory_label(Some((0, None)), false)
        );
        assert_eq!(
            memory_label(Some((gib, Some(2 * gib))), false),
            ("1.0 / 2.0 GiB".into(), false)
        );
        assert_eq!(
            memory_label(Some((2 * gib, Some(gib))), true),
            ("2.0 GiB".into(), true)
        );
        assert!(!memory_label(Some((gib, Some(gib))), false).1);
    }

    #[test]
    fn phrase_recording_never_reads_as_idle_in_the_vr_log() {
        let _lang = astarot_i18n::testing::use_language("ja");
        let summary = LiveAudienceSummary {
            recording_phrase: true,
            ..Default::default()
        };
        assert!(summary.any_live());
        assert_eq!(summary.description(), flow_text::RECORDING_NOW.to_string());
    }

    #[test]
    fn active_voice_without_a_confirmed_destination_never_reads_as_idle() {
        let _lang = astarot_i18n::testing::use_language("en");
        let summary = LiveAudienceSummary {
            tts_live: true,
            ..Default::default()
        };
        assert_eq!(summary.description(), words::UNKNOWN.to_string());
    }
}
