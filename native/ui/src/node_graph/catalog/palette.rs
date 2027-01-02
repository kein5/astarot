//! Browser for the existing Add Node and Link Release catalog.
use super::*;
use super::super::card_frame::draw_kind_icon_zoomed;
use super::super::search::port_label;
use astarot_core::controller::messages::plan::free_graph::PortSpec;
use cpui::{IconName, Painter, Rect, Response};
use ng::stage2 as words;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Section {
    #[default]
    All,
    Recent,
    Favorites,
    Category(NodeCategory),
}

impl Section {
    fn label(self) -> String {
        match self {
            Self::All => words::PALETTE_ALL.to_string(),
            Self::Recent => words::PALETTE_RECENT.to_string(),
            Self::Favorites => words::PALETTE_FAVORITES.to_string(),
            Self::Category(cat) => category_label(cat),
        }
    }
}

const PORTS: [Option<PortKind>; 5] = [None, Some(PortKind::Audio), Some(PortKind::Text), Some(PortKind::Event), Some(PortKind::Image)];

fn port_name(kind: PortKind) -> String {
    if kind == PortKind::Event { words::PALETTE_EVENT } else { port_label(kind) }.to_string()
}

// Remember identifiers only. A missing or changed plugin must never be added
// from a stale copy of its manifest.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum EntryId {
    Kind(String),
    Plugin(String, Option<String>),
}

impl CatalogEntry {
    fn id(&self) -> EntryId {
        match &self.plugin {
            None => EntryId::Kind(self.kind.clone()),
            Some(p) => EntryId::Plugin(p.entry.manifest.id.clone(), p.declared_node.clone()),
        }
    }

    pub(super) fn ports(&self) -> (&'static [PortSpec], &'static [PortSpec]) {
        if let Some(p) = &self.plugin {
            let role = p.declared_node.as_deref().and_then(|id| p.entry.manifest.declared_node(id)).and_then(|n| n.plugin_role());
            ports_for_plugin_role(role)
        } else {
            ports_for_kind(&self.kind)
        }
    }

    fn confirm(&self) -> bool {
        self.plugin.is_none() && requires_consent_kind(&self.kind)
    }

    fn aria(&self) -> String {
        if self.confirm() { format!("{} ({})", self.title, words::STATUS_CONFIRM_ARIA) } else { self.title.clone() }
    }
}

#[derive(Debug, Default)]
pub(super) struct Browser {
    section: Section,
    port: Option<PortKind>,
    recent: Vec<EntryId>,
    favorites: Vec<EntryId>,
    current: usize,
    reveal: bool,
    search_focused: bool,
    pointer: Option<(f32,f32)>,
}

impl Browser {
    pub(super) fn reset(&mut self) {
        self.section = Section::All;
        self.port = None;
        self.first();
        self.search_focused = false;
        self.pointer = None;
    }

    fn first(&mut self) {
        self.current = 0;
        self.reveal = true;
    }

    fn select(&mut self, section: Section) {
        self.section = section;
        self.first();
    }

    fn matching(&self, entry: &CatalogEntry, section: Section) -> bool {
        match section {
            Section::All => true,
            Section::Category(cat) => cat == entry.category,
            Section::Recent => self.recent.contains(&entry.id()),
            Section::Favorites => self.favorites.contains(&entry.id()),
        }
    }

    fn visible<'a>(&self, entries: &'a [CatalogEntry]) -> Vec<&'a CatalogEntry> {
        let mut rows: Vec<_> = entries.iter().filter(|e| self.matching(e, self.section)).collect();
        if self.section == Section::Recent {
            rows.sort_by_key(|entry| self.recent.iter().position(|id| id == &entry.id()));
        } else {
            rows.sort_by_key(|entry| NodeCategory::ALL.iter().position(|cat| cat == &entry.category));
        }
        rows
    }

    fn choose(&mut self, entry: &CatalogEntry, mode: AddDialogMode) -> AddDialogAction {
        let id = entry.id();
        self.recent.retain(|old| old != &id);
        self.recent.insert(0, id);
        self.recent.truncate(4);
        match &entry.plugin {
            Some(choice) => AddDialogAction::ChoosePlugin { choice: choice.clone(), mode },
            None => AddDialogAction::ChooseKind { kind: entry.kind.clone(), mode },
        }
    }
}

fn pressed(ui: &mut Ui<'_>, response: &Response) -> bool {
    response.clicked() || (response.focused() && (ui.take_key(Key::Enter) || ui.take_key(Key::Space)))
}

fn sections() -> impl Iterator<Item = Section> {
    [Section::All, Section::Recent, Section::Favorites].into_iter().chain(NodeCategory::ALL.into_iter().map(Section::Category))
}

impl AddNodeDialog {
    pub(super) fn show_browser(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, stops: &mut TabStops, heading: &str, mode: AddDialogMode, area: (f32,f32)) -> Option<AddDialogAction> {
        let (win_w, win_h) = area;
        let scale = (theme.ui_scaling_percent as f32 / 100.).clamp(0.9, 2.).min((win_h / 300.).max(1.));
        let w = (win_w - 24.).min(884. * scale);
        let h = (win_h - 8.).min(564. * scale);
        let narrow = w < 740. * scale || w < ui.font_system().measure(Font::ui(theme.typography.body), heading) + 555.*scale;
        let rail_label = Font::ui(12.5*scale).weight(FontWeight::MEDIUM);
        let rail = sections().map(|section| ui.font_system().measure(rail_label, &section.label()) + 54.*scale)
            .fold(188.*scale, f32::max).min(w * 0.32);
        let mut action = None;
        let mut submit = false;
        let pal = theme.palette;
        // Leave composition and caret movement to the input.
        let plain = ui.input().preedit.is_empty();
        if plain && self.query.is_empty() && !self.focus_search {
            let direction = if ui.take_key(Key::Right) { 1 } else if ui.take_key(Key::Left) { -1 } else { 0 };
            if direction != 0 {
                let choices: Vec<_> = std::iter::once(Section::All).chain(NodeCategory::ALL.into_iter().map(Section::Category)).collect();
                let pos = choices.iter().position(|s| *s == self.browser.section).unwrap_or(0);
                self.browser.select(choices[(pos as isize + direction).rem_euclid(choices.len() as isize) as usize]);
                self.focus_search = true;
            }
        }
        ui.column().absolute().left(0.).top(0.).fill().bg(super::super::graph_ground(theme).alpha(0.62))
            .items_center().justify_center().children(|ui| {
                ui.column().w(w).h(h).bg(pal.canvas).rounded(theme.radii.dialog).border(1., pal.dialog_border).overflow_hidden()
                    .children(segal_cpui::on_raised(theme, |ui| {
                        ui.row().w_fill().px(12.).py(8.).gap(10.).items_center().children(|ui| {
                            if !narrow {
                                ui.text(heading).font_weight(FontWeight::SEMIBOLD).text_size(theme.typography.body).truncate();
                            }
                            let close = ng::INSPECTOR_CLOSE.to_string();
                            let hint = if narrow && matches!(mode, AddDialogMode::LinkRelease(_)) { heading.to_owned() } else { words::ADD_NODE_SEARCH_PLACEHOLDER.to_string() };
                            let typed = !self.browser.search_focused && plain && !ui.input().text.is_empty() && !self.focus_search;
                            if typed {
                                self.query.push_str(&ui.input().text);
                                self.focus_search = true;
                            }
                            let field = ui.text_input(&mut self.query).w_fill().small().h(30.*scale)
                                .icon(IconName::Search).placeholder(&hint).aria_label(heading).response();
                            if std::mem::take(&mut self.focus_search) { ui.focus(&field); }
                            self.browser.search_focused = field.focused();
                            if field.changed() || typed { self.browser.select(Section::All); }
                            submit = field.submitted() && plain;
                            if field.focused() && plain && ui.take_key(Key::Escape) { action = Some(AddDialogAction::Close); }
                            let filters = if !narrow { self.browser.filters(ui, theme, scale) } else { Vec::new() };
                            let (style, side) = crate::icon_square(ui, true);
                            let x = ui.with_theme(style, |ui| {
                                ui.button("").w(side).icon(IconName::Close).small().ghost().aria_label(&close).response()
                            });
                            segal_cpui::tooltip(ui, theme, &x, &close);
                            if x.clicked() { action = Some(AddDialogAction::Close); }
                            stops.add(&x);
                            stops.add(&field);
                            for response in filters { stops.add(&response); }
                        });
                        if narrow {
                            ui.row().w_fill().justify_center().pb(4.).children(|ui| {
                                for response in self.browser.filters(ui, theme, scale.min(w / 365.)) { stops.add(&response); }
                            });
                        }
                        let mut entries = self.filtered_entries();
                        if let Some(port) = self.browser.port {
                            entries.retain(|entry| {
                                let (inputs, outputs) = entry.ports();
                                inputs.iter().chain(outputs).any(|p| p.kind == port)
                            });
                        }
                        ui.column().h(1.).w_fill().bg(pal.border).children(|_| {});
                        let selected = ui.row().fill().children(|ui| {
                            ui.column().w(rail).h_fill().bg(pal.rail).children(|ui| {
                                self.browser.rail(ui, theme, stops, &entries, scale, h);
                            });
                            ui.column().w(1.).h_fill().bg(pal.border).children(|_| {});
                            let rows = self.browser.visible(&entries);
                            let last = rows.len().saturating_sub(1);
                            self.browser.current = self.browser.current.min(last);
                            if plain {
                                if ui.take_key(Key::Down) {
                                    self.browser.current = (self.browser.current + 1).min(last);
                                    self.browser.reveal = true;
                                    self.focus_search = !self.browser.search_focused;
                                }
                                if ui.take_key(Key::Up) {
                                    self.browser.current = self.browser.current.saturating_sub(1);
                                    self.browser.reveal = true;
                                    self.focus_search = !self.browser.search_focused;
                                }
                            }
                            let mut clicked = None;
                            ui.key(("palette-list", self.browser.section, self.browser.port), |ui| {
                                ui.scroll().scrollbar(cpui::Scrollbar::Auto).scrollbar_gutter().fill().children(|ui| {
                                    clicked = self.browser.list(ui, theme, stops, &rows, w - rail - 36., scale);
                                });
                            });
                            if let Some(entry) = clicked.or(submit.then_some(self.browser.current)).and_then(|i| rows.get(i)) {
                                action = Some(self.browser.choose(entry, mode));
                            }
                            rows.get(self.browser.current).copied()
                        });
                        if let Some(entry) = selected {
                            self.browser.footer(ui, theme, stops, entry, w, scale);
                        }
                    }));
            });
        action
    }
}

fn ground(p: &mut Painter<'_>, theme: &SegalTheme, selected: bool) {
    let (w, h) = p.size();
    let pal = theme.palette;
    let r = Rect::new(0.,0.,w,h);
    let bg = if selected { pal.selected } else { pal.surface };
    if p.response().focused() {
        fill_bordered(p, r, 6., bg, pal.focus);
    } else if selected {
        fill_bordered(p, r, 6., bg, pal.primary.alpha(0.5));
    } else if p.response().hovered() {
        p.rounded(r, 6., pal.surface_elevated);
    }
}

impl Browser {
    fn filters(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, scale: f32) -> Vec<Response> {
        let mut controls = Vec::new();
        ui.row().p(2.).bg(theme.palette.rail).rounded(8.).children(|ui| {
            for kind in PORTS {
                let name = kind.map(port_name).unwrap_or_else(|| words::PALETTE_ALL.to_string());
                let aria = if kind.is_none() { words::PALETTE_ALL_PORTS.to_string() } else { name.clone() };
                let font = Font::ui(12. * scale);
                let size = ui.font_system().measure(font, &name) + if kind.is_some() { 26. * scale } else { 16. * scale };
                let response = ui.canvas(size, 25. * scale).keys(&[Key::Enter,Key::Space])
                    .aria_role(Role::Button).aria_label(&aria).paint(|p| {
                        ground(p, theme, self.port == kind);
                        if let Some(k) = kind { dot(p, 8.*scale, 12.5*scale, 2.7*scale, port_kind_color(k, theme)); }
                        p.text(font, ((if kind.is_some(){16.}else{8.})*scale,5.*scale), &name, theme.palette.text);
                    });
                if pressed(ui,&response) {
                    self.port = kind;
                    self.first();
                }
                controls.push(response);
            }
        });
        controls
    }

    fn rail(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, stops: &mut TabStops, entries: &[CatalogEntry], scale: f32, height:f32) {
        let row_height = ((height - 129.*scale - 54.)/9.).clamp(18.*scale, 30.*scale);
        ui.scroll().scrollbar(cpui::Scrollbar::Auto).fill().children(|ui| {
            ui.column().w_fill().p(8.).gap(2.).children(|ui| {
                for section in sections() {
                    if section == Section::Category(NodeCategory::Input) {
                        ui.column().w_fill().h(1.).my(6.).bg(theme.palette.border).children(|_| {});
                    }
                    let name = section.label();
                    let count = entries.iter().filter(|e| self.matching(e, section)).count().to_string();
                    let selected = self.section == section;
                    let response = ui.canvas(Sizing::FILL, row_height).keys(&[Key::Enter, Key::Space])
                        .aria_role(Role::Button).aria_label(&name).aria_description(&count).paint(|p| {
                            let (w,h) = p.size();
                            ground(p, theme, selected);
                            let icon = match section {
                                Section::Recent => Some(IconName::History),
                                Section::Favorites => Some(IconName::Star),
                                _ => None,
                            };
                            let pal = theme.palette;
                            let mut x = 9.;
                            if let Some(icon) = icon.filter(|_| w > 126.*scale) {
                                p.icon(icon, Rect::new(x,h*0.5-7.,14.,14.),pal.secondary_text);
                                x += 20.;
                            }
                            let count_font = Font::ui(11.5*scale);
                            let right = w - 8. - p.measure(count_font,&count);
                            let font = Font::ui(12.5*scale).weight(FontWeight::MEDIUM);
                            let label = fit_text_width(p,font,&name,(right-x-5.).max(1.));
                            p.text(font,(x,h*0.5-8.*scale),&label, if selected {pal.text} else {pal.secondary_text});
                            p.text(count_font,(right,h*0.5-7.*scale),&count,pal.description_text);
                        });
                    stops.add(&response);
                    if response.focused() || (selected && self.reveal) { ui.scroll_into_view(&response); }
                    if pressed(ui,&response) { self.select(section); }
                    segal_cpui::tooltip(ui, theme, &response, &name);
                }
            });
        });
    }

    fn list(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, stops: &mut TabStops, rows: &[&CatalogEntry], width: f32, scale: f32) -> Option<usize> {
        let mut choice = None;
        let detail = self.section != Section::All;
        let columns = if !detail && width >= 540.*scale { 2 } else { 1 };
        let mut start = 0;
        let mut focused = None;
        let mut hovered = None;
        ui.column().w_fill().px(12.).py(8.).gap(3.).children(|ui| {
            if rows.is_empty() {
                ui.text(words::ADD_NODE_EMPTY.to_string()).aria_role(Role::Status);
            }
            while start < rows.len() {
                let cat = rows[start].category;
                let end = if detail { rows.len() } else { start + rows[start..].iter().take_while(|e| e.category == cat).count() };
                let label = if detail { self.section.label() } else { category_label(cat) };
                let pal = theme.palette;
                ui.row().w_fill().pt(if start > 0 { 10. } else { 1. }).children(|ui| {
                    ui.text(label).w_fill().text_size(12.*scale).font_weight(FontWeight::SEMIBOLD).text_color(pal.secondary_text);
                    ui.text((end-start).to_string()).text_size(12.*scale).text_color(pal.description_text);
                });
                ui.column().w_fill().h(1.).bg(pal.border).children(|_| {});
                for base in (start..end).step_by(columns) {
                    ui.row().w_fill().gap(8.).children(|ui| {
                        for index in base..base+columns {
                            if index >= end {
                                ui.column().w_fill().children(|_| {});
                                continue;
                            }
                            let entry = rows[index];
                            let selected = index == self.current;
                            let response = ui.key(("ng-add-tile",entry.id()), |ui| {
                                row(ui,theme,entry,selected,detail,scale,width)
                            });
                            stops.add(&response);
                            if pressed(ui, &response) { choice = Some(index); }
                            if (response.focused() && !self.reveal) || (selected && self.reveal) { ui.scroll_into_view(&response); }
                            if response.focused() { focused = Some(index); }
                            if response.hovered() && self.pointer != ui.input().pointer { hovered = Some(index); }
                            segal_cpui::tooltip(ui, theme, &response, format!("{}\n{}", entry.aria(), entry.description));
                        }
                    });
                }
                start = end;
            }
        });
        if let Some(index) = hovered.or(focused).filter(|_| !self.reveal) {
            self.current = index;
        }
        self.pointer = ui.input().pointer;
        self.reveal = false;
        choice
    }

    fn footer(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme, stops: &mut TabStops, entry: &CatalogEntry, width: f32, scale: f32) {
        let id = entry.id();
        let favorite = self.favorites.contains(&id);
        let name = if favorite { words::PALETTE_UNFAVORITE } else { words::PALETTE_FAVORITE }.to_string();
        let pal = theme.palette;
        ui.column().w_fill().h(1.).bg(pal.border).children(|_| {});
        ui.row().w_fill().items_center().bg(pal.rail).px(8.).children(|ui| {
            let needed = ui.font_system().measure(Font::ui(12.*scale), &entry.description)
                + ui.font_system().measure(Font::ui(13.*scale), &entry.title);
            let small = width < 760.*scale || needed + (if entry.confirm() {360.} else {265.})*scale > width;
            let description = format!("{}\n{}",entry.aria(),entry.description);
            let response = ui.canvas(Sizing::FILL,if small { 56.*scale } else {44.*scale})
                .aria_role(Role::Status).aria_label(&description).paint(|p| {
                    let (w,h) = p.size();
                    let cy = if small { h*0.26 } else { h*0.5 };
                    let font = Font::ui(12.*scale);
                    let bold = Font::ui(13.*scale).weight(FontWeight::SEMIBOLD);
                    let mut right = w - 4.;
                    if entry.confirm() {
                        let confirm = words::PALETTE_CONFIRM.to_string();
                        right -= p.measure(font,&confirm);
                        p.text(font,(right,cy-7.5*scale),&confirm,pal.state_warning);
                        right -= 19.;
                        p.icon(IconName::Warning,Rect::new(right,cy-6.,12.,12.),pal.state_warning);
                    }
                    let (icon,color) = kind_visual(&entry.kind,theme);
                    draw_kind_icon_zoomed(p,icon,(12.*scale,cy),0.8*scale,color);
                    let title = segal_cpui::node_card::fit_identifier(p,bold,&entry.title,(right*0.4).max(1.));
                    p.text(bold,(28.*scale,cy-8.*scale),&title,pal.text);
                    let mut x = 40.*scale+p.measure(bold,&title);
                    if right-x > 145.*scale {
                        x = draw_port_words(p,theme,entry,x,cy,font)+12.;
                    }
                    let (x,y,limit) = if small {(6.,h*0.74,w)} else {(x,cy,right)};
                    let text = fit_text_width(p,font,&entry.description,(limit-x-5.).max(1.));
                    p.text(font,(x,y-7.5*scale),&text,pal.secondary_text);
                });
            segal_cpui::tooltip(ui, theme, &response, description);
            let (style, side) = crate::icon_square(ui, true);
            let star = ui.with_theme(style, |ui| {
                let star = ui.button("").w(side).icon(IconName::Star).small();
                let star = if favorite {star.outline()} else {star.ghost()};
                star.aria_label(&name).response()
            });
            segal_cpui::tooltip(ui, theme, &star, &name);
            stops.add(&star);
            if star.clicked() {
                if favorite { self.favorites.retain(|old| *old != id); }
                else { self.favorites.push(id); }
            }
        });
    }
}

// Wrap long descriptions at the measured width, keeping each row a single hit target.
fn lines<'a>(ui: &Ui<'_>, font: Font, text: &'a str, width: f32) -> Vec<&'a str> {
    let mut lines = Vec::new();
    for mut rest in text.lines() {
        while !rest.is_empty() {
            let end = ui.font_system().index_at_row(font, rest, 0..rest.len(), cpui::TextDirection::Ltr, width);
            if end >= rest.len() {
                lines.push(rest);
                break;
            }
            let end = end.max(rest.chars().next().unwrap().len_utf8());
            let part = &rest[..end];
            let split = part.rfind(' ').filter(|i| *i > end/2).unwrap_or(end);
            lines.push(&rest[..split]);
            rest = rest[split..].trim_start();
        }
    }
    lines
}

fn row(ui: &mut Ui<'_>, theme: &SegalTheme, entry: &CatalogEntry, selected: bool, detail: bool, scale: f32, width:f32) -> Response {
    let font = Font::ui(12.5*scale).weight(FontWeight::MEDIUM);
    let desc_font = Font::ui(12.*scale);
    let stacked = width < 490.*scale;
    let start = 28.*scale;
    let x = if stacked { start } else { (ui.font_system().measure(font,&entry.title)+start+12.).clamp(160.*scale,width*0.5) };
    let lines = if detail {
        lines(ui,desc_font,&entry.description,(width-x-if stacked {14.} else {75.}).max(55.))
    } else { Vec::new() };
    let extra = lines.len().saturating_sub(usize::from(!stacked)) as f32 * 16.*scale;
    ui.canvas(Sizing::FILL,if detail {32.*scale+extra} else {31.*scale})
        .keys(&[Key::Enter,Key::Space]).aria_role(Role::Button).aria_label(entry.aria()).aria_description(&entry.description)
        .paint(|p| {
            let (w,h) = p.size();
            ground(p,theme,selected);
            let cy = if stacked && detail {15.*scale} else {h*0.5};
            let (glyph,color) = kind_visual(&entry.kind,theme);
            draw_kind_icon_zoomed(p,glyph,(start*0.5,cy),0.78*scale,color);
            let end = draw_micro_ports(p,theme,entry,w-6.,cy,entry.confirm());
            let right = if detail && !stacked {x} else {end};
            let text = segal_cpui::node_card::fit_identifier(p,font,&entry.title,(right-start-6.).max(1.));
            p.text(font,(start,cy-8.*scale),&text,theme.palette.text);
            let top = if stacked { 24.*scale } else { 8.*scale };
            for (i,line) in lines.iter().enumerate() {
                p.text(desc_font,(x,top+i as f32*16.*scale),line,theme.palette.secondary_text);
            }
        })
}

fn fill_bordered(p: &mut Painter<'_>, rect: Rect, radius: f32, fill: Color, border: Color) {
    p.rounded(rect, radius, border);
    let inner = Rect::new(rect.x + 1.0, rect.y + 1.0, (rect.w - 2.0).max(0.0), (rect.h - 2.0).max(0.0));
    p.rounded(inner, (radius - 1.0).max(0.0), fill);
}

fn dot(p: &mut Painter<'_>, cx: f32, cy: f32, r: f32, color: Color) {
    p.rounded(Rect::new(cx - r, cy - r, r * 2.0, r * 2.0), r, color);
}

fn draw_micro_ports(
    p: &mut Painter<'_>,
    theme: &SegalTheme,
    entry: &CatalogEntry,
    right_x: f32,
    cy: f32,
    needs_consent: bool,
) -> f32 {
    let (in_ports, out_ports) = entry.ports();
    let pal = theme.palette;
    let r = 2.4;
    let arrow_cx = right_x - 20.0;
    let arrow_color = pal.description_text.alpha(0.55);

    if in_ports.is_empty() && out_ports.is_empty() {
        p.line((arrow_cx - 4.0, cy), (arrow_cx + 4.0, cy), 1.0, arrow_color);
    } else {
        p.line((arrow_cx - 3.5, cy), (arrow_cx + 3.0, cy), 1.0, arrow_color);
        p.line((arrow_cx + 1.0, cy - 2.0), (arrow_cx + 3.2, cy), 1.0, arrow_color);
        p.line((arrow_cx + 1.0, cy + 2.0), (arrow_cx + 3.2, cy), 1.0, arrow_color);

        for (i, port) in in_ports.iter().take(2).enumerate() {
            let cx = arrow_cx - 8.0 - (i as f32) * 6.5;
            dot(p, cx, cy, r, port_kind_color(port.kind, theme).alpha(0.88));
        }
        for (i, port) in out_ports.iter().take(2).enumerate() {
            let cx = arrow_cx + 7.5 + (i as f32) * 6.5;
            dot(p, cx, cy, r, port_kind_color(port.kind, theme).alpha(0.88));
        }
    }

    let in_span = match in_ports.len() {
        0 => 8.0,
        1 => 13.0,
        _ => 20.0,
    };
    let mut left_edge = arrow_cx - in_span - 3.0;
    if needs_consent {
        let icon_s = 11.5;
        let ix = left_edge - icon_s - 3.0;
        p.icon(
            IconName::Warning,
            Rect::new(ix, cy - icon_s * 0.5, icon_s, icon_s),
            pal.state_warning.alpha(0.78),
        );
        left_edge = ix - 4.0;
    }
    left_edge
}

/// Draw port flow in words with tiny colored dots (for the bottom detail strip).
/// Returns the x position after the drawn port summary.
fn draw_port_words(
    p: &mut Painter<'_>,
    theme: &SegalTheme,
    entry: &CatalogEntry,
    mut x: f32,
    cy: f32,
    font: Font,
) -> f32 {
    let (in_ports, out_ports) = entry.ports();
    let pal = theme.palette;
    let text_y = cy - 7.5 * (theme.ui_scaling_percent as f32 / 100.).clamp(0.9,2.);

    if in_ports.is_empty() && out_ports.is_empty() {
        let label = "—";
        p.text(font, (x, text_y), label, pal.description_text);
        return x + p.measure(font, label);
    }

    let draw_side = |direction, p: &mut Painter<'_>, ports: &[PortSpec], x: &mut f32| {
        if ports.is_empty() {
            let dash = "—";
            p.text(font, (*x, text_y), dash, pal.description_text);
            *x += p.measure(font, dash);
            return;
        }
        // Deduplicate same-kind ports for concise display while showing distinct labels if needed.
        let mut shown: Vec<(PortKind, String)> = Vec::new();
        for port in ports {
            let name = if port.kind == PortKind::Event {port_name(port.kind)} else {port_display_label(&entry.kind,direction,port.id,port.kind)};
            if !shown.iter().any(|(k, n)| *k == port.kind && *n == name) {
                shown.push((port.kind, name));
            }
        }
        for (idx, (pk, name)) in shown.iter().enumerate() {
            if idx > 0 {
                let sep = "・";
                p.text(font, (*x, text_y), sep, pal.description_text);
                *x += p.measure(font, sep);
            }
            dot(p, *x + 3.0, cy, 2.8, port_kind_color(*pk, theme));
            *x += 9.0;
            p.text(font, (*x, text_y), name, pal.secondary_text);
            *x += p.measure(font, name);
        }
    };

    draw_side(PortDirection::In,p, in_ports, &mut x);
    x += 5.0;
    let arrow = "→";
    p.text(font, (x, text_y), arrow, pal.description_text);
    x += p.measure(font, arrow) + 5.0;
    draw_side(PortDirection::Out,p, out_ports, &mut x);
    x
}