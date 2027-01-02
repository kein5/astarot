//! The frame of the settings: the menu of pages, the search, the uses and the page shown.
//!
//! It took the form of the `ConfigPage` of 0.8.x's Tauri UI: the pages in their groups
//! ([`pages`]), a search over the settings ([`search`]), the uses that choose which pages
//! the menu shows ([`usage`]), and the page open now with its folds. It knows no window:
//! [`SettingsFrame::show`] draws into the space it is given, so the same frame serves a settings
//! window of its own and a page of another window. What hosts it brings the title bar, the way out
//! and anything said about saving.
//!
//! # State
//!
//! The frame keeps what belongs to it: the page open, the words in the search, which folds are
//! open, and whether "More pages" shows the pages the uses leave out. Each page's row of the menu
//! says what the page is set to now ([`mod@summary`]). The uses themselves are
//! settings (`USAGE_PRESETS`, `USAGE_ENVIRONMENT`), read each frame and written when the user
//! picks one. Picking a use changes what is shown and nothing else.
//!
//! # A page
//!
//! The host draws the page's content in the closure it gives [`SettingsFrame::show`], through a
//! [`PageUi`]:
//!
//! ```no_run
//! use astarot_ui::settings_frame::{FrameContext, PageId, PageUi, SettingsFrame, sections};
//! use cpui::Ui;
//!
//! fn draw(frame: &mut SettingsFrame, ui: &mut Ui<'_>, cx: &FrameContext<'_>) {
//!     frame.show(ui, cx, &mut |ui: &mut Ui<'_>, page: &mut PageUi<'_>| match page.id() {
//!         PageId::Appearance => {
//!             // What the search leads to: a section, named as its settings name it.
//!             page.section(ui, sections::DISPLAY, |ui, _| {
//!                 ui.text("The rows of the section");
//!             });
//!             // What is set once and left alone, behind "More settings".
//!             page.advanced(ui, |ui, _| {
//!                 ui.text("The rows set once");
//!             });
//!         }
//!         // A page without content says that its settings are not ready.
//!         _ => page.pending(ui),
//!     });
//! }
//! ```
//!
//! A page that reads the core's state or calls its endpoints takes the link from
//! [`PageUi::core`] and the slices that changed since the last frame from [`PageUi::changed`].
//! It keeps its own [`RequestSlot`](crate::core_link::RequestSlot)s and sends only when the user
//! acts: drawing a page sends nothing.
//!
//! ```no_run
//! use astarot_core::ui_snapshot::Changed;
//! use astarot_ui::settings_frame::PageUi;
//!
//! struct Appearance {
//!     scaling: i64,
//! }
//!
//! fn read(state: &mut Appearance, page: &PageUi<'_>) {
//!     // Read again only what changed. Reading sends nothing to the core.
//!     if let Some(link) = page.core().filter(|_| page.changed().touches(Changed::APPEARANCE)) {
//!         state.scaling = link.with_slices(|slices| slices.appearance.ui_scaling);
//!     }
//! }
//! ```
//!
//! # Keyboard
//!
//! Tab goes through the search, the menu and the page in that order; the button of the uses stands
//! in the menu, above the groups it chooses pages of. F6 goes past them, between the
//! menu and the page. In the search,
//! Down and Up move through the results, Enter opens the one marked (the first when none is) and
//! Escape puts the results away and stays in the field. A result opens its page with the folds
//! around the setting opened, brings the setting's section into view, marks it for a moment and
//! moves the keyboard there. A link to a page moves it to the page's name.

mod menu_row;
pub mod pages;
pub mod search;
pub mod summary;
pub mod usage;

use std::collections::HashSet;
use std::time::Duration;

use astarot_core::config::Config;
use astarot_core::ui_snapshot::Changed;
use astarot_i18n::keys::config_page::{self as menu_text, common as common_text, search as search_text, usage_presets};
use astarot_i18n::keys::cpui::settings::frame as frame_text;
use astarot_i18n::tr;
use cpui::accesskit::Role;
use cpui::{Color, Font, FontWeight, IconName, Key, Place, Rect, Response, Sizing, Style, Theme, Ui, Widget};
use segal_cpui::{ReadoutTone, SegalTheme, fold, middle_ellipsis, setting_content_max_width, status_readout};

use crate::core_link::{CoreLink, Watch};
use crate::scroll_anchor::{AnchorKind, ScrollAnchor};
use crate::areas::Area;
use crate::tab_stops::TabStops;
use menu_row::{MenuRow, ROW_PADDING, menu_row, words_scale};

pub use pages::{FIRST_NODE_GROUP, MENU, PAGES, PageGroup, PageId, PageSpec, split_feature_label};
pub use search::{SETTINGS, SettingEntry, sections};
pub use summary::MenuNews;
use summary::{Summary, summary};
pub use usage::{Environment, Purpose, Usage};

/// The menu's column, in logical px at 100% UI scaling: in a frame of [`WIDE_BASE`] or wider, and
/// in a narrower one.
const MENU_WIDTH_BASE: f32 = 256.0;
const MENU_WIDTH_TIGHT_BASE: f32 = 220.0;
const WIDE_BASE: f32 = 860.0;
/// The narrowest a page gets beside the menu, in logical px at 100% UI scaling. In a narrower
/// frame a field that shows the page open takes the menu's place.
const PAGE_MIN_WIDTH_BASE: f32 = 480.0;
/// The narrowest column that holds a page's name and the controls beside it on one line, at the
/// UI scaling 100%.
const HEAD_ROW_BASE: f32 = 240.0;
/// The room at each side of a page beside the menu: in a frame of [`WIDE_BASE`] or wider, and in a
/// narrower one. It does not grow with the UI scaling, which needs the room for words.
const PAGE_SIDE: f32 = 32.0;
const PAGE_SIDE_TIGHT: f32 = 24.0;
/// The room above the menu's column and the page, and at the sides of the menu's rows. What
/// stands over the rows begins where their icons do.
const TOP: f32 = 16.0;
const MENU_SIDE: f32 = 8.0;
/// The room between two rows of the menu.
const ROW_GAP: f32 = 2.0;
/// The narrowest an open menu stands in two columns, in logical px at 100% UI scaling.
const MENU_COLUMNS_BASE: f32 = 480.0;

/// How long after a key the same key still counts as held: longer than a keyboard's delay before
/// it repeats. Nothing says when a key is let go.
pub(crate) const REPEAT_GAP: Duration = Duration::from_millis(1200);

/// How long a setting a search result led to stays marked.
const REVEAL_MARK: Duration = Duration::from_millis(2500);
/// The widest the list of results gets, in logical px at 100% UI scaling.
const RESULTS_WIDTH_BASE: f32 = 360.0;
/// The highest the list of results gets, in logical px at 100% UI scaling.
const RESULTS_HEIGHT_BASE: f32 = 320.0;

/// What the frame is drawn with, each frame.
pub struct FrameContext<'a> {
    pub theme: &'a SegalTheme,
    /// The settings the uses are read from and written to.
    pub config: &'a Config,
    /// The link to the running core, for the pages that read its state or call its endpoints.
    /// The frame itself asks nothing of it.
    pub core: Option<&'a CoreLink>,
    /// The width of the space the frame is drawn in, in logical px.
    pub width: f32,
    /// Whether the frame stands in a scroll area of its host, which scrolls the menu and the
    /// page as one: a window too low for them to scroll on their own. The frame then takes the
    /// height of what it shows. The host calls [`SettingsFrame::end_host_scroll`] with the area
    /// after drawing it.
    pub in_scroll: bool,
    /// The sections of [`sections`] the host does not draw now. The search and
    /// [`SettingsFrame::open_setting`] leave their settings out.
    pub absent_sections: &'a [&'static str],
    /// Pages the host keeps in the menu regardless of the uses picked, such as the speech
    /// recognition page while the microphone can be stopped.
    pub kept_pages: &'a [PageId],
}

/// Where the parts of the frame were laid out in the last frame, for layout tests.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FrameLayout {
    /// Whether the narrow layout was drawn, which keeps the menu behind a button.
    pub narrow: bool,
    pub search: Rect,
    /// The menu, or nothing while its button has it closed.
    pub menu: Rect,
    /// The whole frame: the menu's column and the page.
    pub pane: Rect,
    /// The page, beside the menu or under the search.
    pub page: Rect,
}

/// What the host adds to the frame. Each closure is called once a frame, and may draw nothing.
pub struct FrameParts<'a> {
    /// Above the search where the menu stands beside the page: the heading of the settings.
    pub lead: &'a mut dyn FnMut(&mut Ui<'_>),
    /// At the end of the row with the page's name.
    pub actions: &'a mut dyn FnMut(&mut Ui<'_>),
    /// Under that row: what holds for the page as a whole, such as a change that waits for a restart.
    pub notices: &'a mut dyn FnMut(&mut Ui<'_>),
}

/// A setting a search result led to: its section is brought into view, marked, and takes the
/// keyboard.
#[derive(Debug, Clone, Copy)]
struct Reveal {
    entry: &'static SettingEntry,
    /// The section is still to be scrolled into view.
    scroll: bool,
    /// The keyboard is still to be moved.
    focus: bool,
    /// Whether the section, or the setting's row, declares the place the keyboard lands on.
    landing: bool,
    /// Whether that place is at the head of the row: the row is drawn, and its control takes no
    /// keyboard yet ([`PageUi::row`]).
    at_row: bool,
    /// Whether the section is still marked.
    marked: bool,
    /// When the mark goes away, as [`Ui::elapsed`] counts.
    until: Option<Duration>,
}

/// Whether the keyboard is on the name of the page ([`SettingsFrame::follow_link`]).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum OnName {
    #[default]
    No,
    /// It is moved there as soon as the page is drawn.
    Coming,
    Yes,
}

/// The frame's own state. See the [module](self).
#[derive(Debug, Default)]
pub struct SettingsFrame {
    selection: crate::selection::Selection,
    page: PageId,
    query: String,
    search_matches: search::SearchMatches,
    results_open: bool,
    /// The id of the search result explicitly selected by the keyboard or pointer.
    selected: Option<&'static str>,
    search_was_focused: bool,
    results_rect: Rect,
    results_pointer: Option<(f32, f32)>,
    results_hovered: Option<&'static str>,
    usage_open: bool,
    /// The lists of the uses were just opened: they come into view.
    show_usage_lists: bool,
    /// Whether the button of a narrow frame has the menu open.
    menu_open: bool,
    /// The menu was closed from the keyboard's place in it: the button takes the keyboard.
    focus_menu_button: bool,
    /// Set when the frame successfully writes a usage setting (`USAGE_ENVIRONMENT` or
    /// `USAGE_PRESETS`), so the host can refresh cached views such as developer tools.
    usage_written: bool,
    more_pages: bool,
    /// Set when the user clicks the permanent "First-run setup" action at the foot of the menu.
    open_first_run: bool,
    /// The pages whose "More settings" fold is open.
    advanced_open: HashSet<PageId>,
    /// The other folds that are open, by their page and their key.
    folds_open: HashSet<(PageId, &'static str)>,
    reveal: Option<Reveal>,
    /// What the settings do not say of the pages, for their rows of the menu.
    news: MenuNews,
    /// Sections the host does not draw now, kept in sync with [`FrameContext::absent_sections`].
    absent_sections: Vec<&'static str>,
    /// The page drawn in the previous frame, so switching pages starts with every core slice.
    shown_page: Option<PageId>,
    /// The page changed: its scroll area starts from the top.
    to_top: bool,
    /// The controls of the page open now, so that Tab goes through them where the page scrolls.
    page_stops: TabStops,
    /// The key that pressed a button which handed the keyboard over, and when it came last
    /// ([`PageUi::hand_over`]).
    held: Option<(Key, Duration)>,
    /// The list of pages with the search, as it was drawn last. The keyboard comes in at the page
    /// that is open.
    menu_area: Area,
    /// Keeps the visible section or card pinned when banners above it change height.
    page_anchor: ScrollAnchor,
    /// Set when the page's scroll position was explicitly moved by a page switch.
    anchor_reset: bool,
    /// The page whose row the menu last brought into view.
    menu_page: Option<PageId>,
    /// The row of the page open is to take the keyboard.
    focus_open_row: bool,
    on_name: OnName,
    watch: Watch,
    layout: FrameLayout,
    /// [`FrameContext::in_scroll`] of the last frame.
    was_in_scroll: Option<bool>,
    /// The page and the search went into the host's scroll area in this frame, or out of it.
    /// Their controls then have other ids, and the one with the keyboard hands it over.
    moved: bool,
    /// When enabled by a coverage test, records every `(page, section)` and `(page, row_id)` drawn.
    record_drawn: bool,
    drawn_sections: HashSet<(PageId, &'static str)>,
    drawn_rows: HashSet<(PageId, String)>,
    /// True when hosted inside the padded Settings modal dialog so the rail balances its left
    /// outer padding against the right margin before the vertical divider.
    in_dialog: bool,
}

impl SettingsFrame {
    pub fn new() -> Self {
        Self::default()
    }

    /// The page open now.
    pub fn page(&self) -> PageId {
        self.page
    }

    /// Opens a page, from its top. The menu shows the page while it is open, whatever the uses.
    pub fn open_page(&mut self, page: PageId) {
        self.menu_open = false;
        if self.page != page {
            self.page = page;
            self.to_top = true;
            self.reveal = None;
        }
    }

    /// Opens a page from a link, which goes away with the screen it stands on. The keyboard would
    /// be lost with the link: it goes to the page's name, and Tab goes on into the page.
    pub fn follow_link(&mut self, page: PageId) {
        self.open_page(page);
        self.on_name = OnName::Coming;
    }

    /// Moves the keyboard to the menu's row of the page open, as the Tauri UI does when the
    /// settings are opened: a keyboard user starts from where they are in the menu. For the host
    /// to call when it brings the settings up.
    pub fn focus_open_page(&mut self) {
        self.focus_open_row = true;
    }

    /// Tells the menu what the settings do not say of the pages.
    pub fn set_news(&mut self, news: MenuNews) {
        self.news = news;
    }

    /// Tells the frame whether it is hosted inside a padded modal dialog.
    pub fn set_in_dialog(&mut self, in_dialog: bool) {
        self.in_dialog = in_dialog;
    }

    fn menu_insets(&self, theme: &SegalTheme) -> (f32, f32) {
        if self.in_dialog {
            (0.0, theme.spacing.medium)
        } else {
            (MENU_SIDE, MENU_SIDE)
        }
    }

    /// Records which sections of [`sections`] the host does not draw now, so
    /// [`Self::open_setting`] can reject them even before the first [`Self::show`].
    pub fn set_absent_sections(&mut self, sections: &[&'static str]) {
        self.absent_sections.clear();
        self.absent_sections.extend_from_slice(sections);
    }

    /// Opens the page of a setting on that setting, as a search result does: the folds around it
    /// open, its section comes into view and is marked for a moment, and the keyboard moves
    /// there. Returns `false` for an id that is no setting of [`SETTINGS`] or whose section the
    /// host does not draw now.
    pub fn open_setting(&mut self, id: &str) -> bool {
        let Some(entry) = SettingEntry::find(id) else {
            return false;
        };
        if self.absent_sections.contains(&entry.section) {
            return false;
        }
        self.reveal_entry(entry);
        true
    }

    fn reveal_entry(&mut self, entry: &'static SettingEntry) {
        self.query.clear();
        self.results_open = false;
        self.selected = None;
        self.menu_open = false;
        self.page = entry.page;
        self.to_top = false;
        if entry.advanced {
            self.advanced_open.insert(entry.page);
        }
        self.reveal = Some(Reveal { entry, scroll: true, focus: true, landing: true, at_row: false, marked: true, until: None });
    }

    fn open_result(&mut self, result: SearchResult) {
        match result {
            SearchResult::Setting { entry, required } => self.reveal_entry(required.unwrap_or(entry)),
            SearchResult::Setup => {
                self.query.clear();
                self.results_open = false;
                self.selected = None;
                self.open_first_run = true;
            }
        }
    }

    /// Returns whether the frame wrote a usage setting since the last call, clearing the flag.
    pub fn take_config_written(&mut self) -> bool {
        std::mem::take(&mut self.usage_written)
    }

    /// Returns whether the user requested First-run setup from the menu or search since the
    /// last call, clearing the flag.
    pub fn take_open_first_run(&mut self) -> bool {
        std::mem::take(&mut self.open_first_run)
    }

    /// The setting a search result led to, while its section is marked or holds the keyboard.
    pub fn revealed_setting(&self) -> Option<&'static SettingEntry> {
        self.reveal.map(|reveal| reveal.entry)
    }

    /// Whether the fold `key` of a page ([`PageUi::fold`]) is open.
    pub fn is_fold_open(&self, page: PageId, key: &'static str) -> bool {
        self.folds_open.contains(&(page, key))
    }

    /// The words in the search field.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Whether the "More settings" fold of a page is open.
    pub fn is_advanced_open(&self, page: PageId) -> bool {
        self.advanced_open.contains(&page)
    }

    /// Whether "More pages" shows the pages the uses leave out.
    pub fn shows_more_pages(&self) -> bool {
        self.more_pages
    }

    /// The list of pages and the page for F6, as they were drawn in this frame.
    pub(crate) fn areas(&self) -> [Area; 2] {
        [self.menu_area, Area { keys: false, entry: self.page_stops.entry() }]
    }

    /// Where the parts were laid out in the last frame.
    pub fn layout(&self) -> FrameLayout {
        self.layout
    }

    /// Enables recording of drawn `(PageId, section)` and `(PageId, row_id)` pairs for search-index
    /// coverage tests.
    #[doc(hidden)]
    pub fn record_drawn_for_test(&mut self, on: bool) {
        self.record_drawn = on;
    }

    /// Returns the recorded `(PageId, section)` and `(PageId, row_id)` pairs drawn while recording
    /// was enabled.
    #[doc(hidden)]
    pub fn drawn_ids_for_test(&self) -> (&HashSet<(PageId, &'static str)>, &HashSet<(PageId, String)>) {
        (&self.drawn_sections, &self.drawn_rows)
    }

    /// Draws the frame into the space of the current container. `content` draws the page open
    /// now; see the [module](self).
    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &FrameContext<'_>,
        content: &mut dyn FnMut(&mut Ui<'_>, &mut PageUi<'_>),
    ) {
        let parts = FrameParts { lead: &mut |_| {}, actions: &mut |_| {}, notices: &mut |_| {} };
        self.show_with(ui, cx, parts, content);
    }

    /// [`Self::show`], with what the host adds.
    pub fn show_with(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &FrameContext<'_>,
        parts: FrameParts<'_>,
        content: &mut dyn FnMut(&mut Ui<'_>, &mut PageUi<'_>),
    ) {
        let FrameParts { lead, actions, notices } = parts;
        let theme = cx.theme;
        self.set_absent_sections(cx.absent_sections);
        let mut usage = Usage::read(cx.config);
        if !usage.has_page(PageId::TalkAi) {
            self.absent_sections.push(sections::HOTKEYS_TALK);
        }
        if !usage.has_page(PageId::TalkAi) || usage.features["talk_ai_proxy"] != true {
            self.absent_sections.push(sections::HOTKEYS_PROXY);
            self.absent_sections.push(sections::TALK_AI_PROXY);
        }
        if usage.features["external_cli_translation"] != true {
            self.absent_sections.push(sections::TRANSLATION_EXTERNAL_CLI);
        }
        for page in cx.kept_pages {
            if !usage.surfaced.contains(page) {
                usage.surfaced.push(*page);
            }
        }
        // A page that is unavailable (an unimplemented stub or an experimental feature that was
        // turned off) gives way to Experimental Features when gated by a feature, or the default
        // page otherwise.
        if !usage.has_page(self.page) {
            self.open_page(if self.page.spec().feature.is_some() {
                PageId::ExperimentalFeatures
            } else {
                PageId::default()
            });
        }
        if self.reveal.is_some_and(|reveal| {
            self.absent_sections.contains(&reveal.entry.section)
                || !usage.has_page(reveal.entry.page)
                || !crate::tts_page::row_visible(reveal.entry.id, &cx.config.get("VOICE_SETTINGS"))
                || !crate::transcription_page::row_visible(reveal.entry.id, &cx.config.get("REALTIME_ASR_SETTINGS"))
        }) {
            self.reveal = None;
        }
        self.expire_reveal(ui);
        self.menu_area = Area::default();
        self.moved = self.was_in_scroll.replace(cx.in_scroll).is_some_and(|was| was != cx.in_scroll);

        let narrow = is_narrow(theme, cx.width);
        self.menu_open &= narrow;
        if narrow && !self.menu_open && std::mem::take(&mut self.focus_open_row) {
            self.focus_menu_button = true;
        }
        let gap = theme.spacing.small;
        let mut layout = FrameLayout { narrow, ..FrameLayout::default() };
        let mut results = None;

        // Neither the window nor the host's scroll area holds the pane to its width: a row that
        // was measured in a wider window would keep it that wide.
        let (_, pane) = ui.with_theme(theme.to_settings_cpui_theme(), |ui| {
            let pane = ui.column().w(cx.width);
            let pane = if cx.in_scroll { pane } else { pane.h_fill() };
            pane.bg(theme.palette.canvas).rounded(theme.radii.group).children_with_response(|ui| {
            // The search and the page each have one parent in both layouts: a control's id comes from
            // its parent, and its focus from its id.
            let body = if narrow { ui.column() } else { ui.row().items_start() };
            let body = if cx.in_scroll { body.w_fill() } else { body.fill() };
            body.children(|ui| {
                let side = page_side(theme, cx.width);
                let half = ((cx.width - 2.0 * side - theme.spacing.medium) * 0.5).max(0.0);
                let stacked = narrow && half < 144.0 * scale(theme);
                let field_width = if stacked { (cx.width - 2.0 * side).max(0.0) } else { half };
                let head = if narrow {
                    let fields = if stacked { ui.column() } else { ui.row() };
                    fields.w_fill().px(side).pt(TOP).pb(theme.spacing.medium).gap(theme.spacing.medium).items_center()
                } else {
                    let head = ui.column().w(menu_width(theme, cx.width)).pt(TOP).gap(gap);
                    if cx.in_scroll { head } else { head.h_fill() }
                };
                head.children(|ui| {
                    if narrow {
                        self.page_field(ui, cx, field_width);
                    }
                    ui.key("settings-search", |ui| {
                        let (menu_left, menu_right) = self.menu_insets(theme);
                        let column = if narrow {
                            ui.column().w(field_width)
                        } else {
                            ui.column().w_fill().pl(menu_left).pr(menu_right).gap(theme.spacing.medium)
                        };
                        column.children(|ui| {
                            if !narrow {
                                lead(ui);
                            }
                            (layout.search, results) = self.search_field(ui, cx, &usage);
                        });
                    });
                    if !narrow {
                        layout.menu = self.menu(ui, cx, &usage);
                    }
                });
                let line = if narrow { ui.column().w_fill().h(1.0) } else { ui.column().w(1.0).h_fill() };
                line.bg(theme.palette.border).children(|_| {});
                let (page, open_menu) = self.page_area(ui, cx, &usage, actions, notices, content);
                layout.page = page;
                if narrow {
                    layout.menu = open_menu;
                }
            });
        })
        });
        layout.pane = pane.rect();
        // The results are declared last, so they lie over the menu and the page.
        match results {
            Some(results) => ui.with_theme(theme.to_settings_cpui_theme(), |ui| {
                self.search_results(ui, cx, layout.search, &results);
            }),
            None => {
                self.results_rect = Rect::default();
                self.results_hovered = None;
                self.results_pointer = ui.pointer();
            }
        }
        self.layout = layout;
    }

    /// Drops the mark of a setting a result led to once its time is over and the keyboard has
    /// left the place it landed on.
    fn expire_reveal(&mut self, ui: &mut Ui<'_>) {
        let now = ui.elapsed();
        let Some(reveal) = self.reveal.as_mut() else {
            return;
        };
        let until = *reveal.until.get_or_insert(now + REVEAL_MARK);
        if now < until {
            ui.request_repaint_after(until - now);
            return;
        }
        reveal.marked = false;
        if !reveal.landing {
            self.reveal = None;
        }
    }

    /// The search field. Returns where it is and, while it has the keyboard and words in it, the
    /// settings found, for [`Self::search_results`] to list under it.
    fn search_field(&mut self, ui: &mut Ui<'_>, cx: &FrameContext<'_>, usage: &Usage) -> (Rect, Option<Vec<SearchResult>>) {
        let label = tr!(search_text::LABEL).to_string();
        let (response, region) = block(ui, segal_cpui::style!(cx.theme, "w-full"), Role::Search, &label, |ui| {
            ui.text_input(&mut self.query)
                .placeholder(tr!(search_text::PLACEHOLDER))
                .icon(IconName::Search)
                .clearable()
                .w_fill()
                .aria_label(&label)
                .response()
        });
        let handed = self.moved && self.search_was_focused;
        if handed {
            ui.focus(&response);
            ui.request_repaint();
        }
        let focused = handed || response.focused();
        let listed = self.results_open && !self.query.trim().is_empty();
        if listed && response.lost_focus() && ui.input().keys.contains(&Key::Escape) {
            // CPUI takes the keyboard out of the field on Escape. The results go away and the
            // keyboard stays in the field.
            self.results_open = false;
            ui.focus(&response);
            ui.request_repaint();
            return (region.rect(), None);
        }
        if response.changed() {
            self.selected = None;
            self.results_open = true;
        }
        if focused && !self.search_was_focused {
            self.results_open = true;
        }
        self.search_was_focused = focused;
        self.menu_area.keys |= focused;
        let over_results = ui.pointer().is_some_and(|at| contains(self.results_rect, at));
        let clicking_results = over_results && (ui.input().pressed || ui.input().down || ui.input().released);
        if !focused && !clicking_results {
            // Leaving the field puts the results away, by Tab (even while the pointer rests over
            // the list) as by a press elsewhere; only an active click on the list keeps it open
            // until release.
            self.results_open = false;
        }
        let has_query = !self.query.trim().is_empty();
        if !(self.results_open && has_query) {
            return (region.rect(), None);
        }

        let host_absent = cx.absent_sections;
        let absent = &self.absent_sections;
        let voice = cx.config.get("VOICE_SETTINGS");
        let asr = cx.config.get("REALTIME_ASR_SETTINGS");
        let settings = self.search_matches.search(&self.query, astarot_i18n::language(), |entry| {
            if host_absent.contains(&entry.section) {
                return false;
            }
            prerequisite(entry, usage).is_some()
                || (usage.has_page(entry.page)
                    && !absent.contains(&entry.section)
                    && crate::tts_page::row_visible(entry.id, &voice)
                    && crate::transcription_page::row_visible(entry.id, &asr))
        });
        let mut results: Vec<_> = settings.into_iter().map(|entry| SearchResult::Setting {
            entry,
            required: prerequisite(entry, usage),
        }).collect();
        if matches_setup(&self.query) {
            results.push(SearchResult::Setup);
        }
        if focused {
            let pressed = |key: Key| ui.input().keys.contains(&key);
            let count = results.len();
            if count > 0 && pressed(Key::Down) {
                let pos = self.selected.and_then(|id| results.iter().position(|entry| entry.id() == id));
                let next = pos.map_or(0, |at| if at + 1 < count { at + 1 } else { 0 });
                self.selected = Some(results[next].id());
            }
            if count > 0 && pressed(Key::Up) {
                let pos = self.selected.and_then(|id| results.iter().position(|entry| entry.id() == id));
                let prev = pos.filter(|at| *at > 0).map_or(count - 1, |at| at - 1);
                self.selected = Some(results[prev].id());
            }
            // Enter opens the result explicitly selected (if it is still in the list), or the
            // first result when none was selected. If the selected setting disappeared, do not
            // open another setting unexpectedly.
            let picked = match self.selected {
                Some(id) => results.iter().find(|entry| entry.id() == id).copied(),
                None => results.first().copied(),
            };
            if response.submitted() {
                if let Some(entry) = picked {
                    self.open_result(entry);
                    ui.request_repaint();
                    return (region.rect(), None);
                }
                self.selected = None;
            }
        }
        // Keep a missing selection across repaints. Enter consumes it without opening
        // the first result, and a new query or arrow key replaces it.
        (region.rect(), Some(results))
    }

    /// The settings the search found, listed under the field at `anchor`, or a line that says
    /// that none was found. A press on a result opens it.
    fn search_results(&mut self, ui: &mut Ui<'_>, cx: &FrameContext<'_>, anchor: Rect, results: &[SearchResult]) {
        let theme = cx.theme;
        let factor = scale(theme);
        let mut picked: Option<SearchResult> = None;
        let (window, height) = ui.window_size();
        // Below flips above if that is the only side that fits. Leave the
        // placement gap and the window inset free on either side.
        let room = anchor.y.max(height - anchor.y - anchor.h) - 4.0 - theme.spacing.medium;
        let limit = (RESULTS_HEIGHT_BASE * factor).min(room.max(0.0));
        let width = anchor.w.max((RESULTS_WIDTH_BASE * factor).min(window - 2.0 * theme.spacing.medium)).max(0.0);
        let query = self.query.clone();
        let selected = self.selected;
        let mut hovered: Option<&'static str> = None;
        let (_, panel) = ui
            .overlay(Place::Below(anchor))
            .w(width)
            .bg(theme.palette.surface_elevated)
            .rounded(theme.radii.control)
            .shadow(16.0, 4.0, theme.palette.shadow)
            .children_with_response(|ui| {
                if results.is_empty() {
                    let words = tr!(search_text::NO_RESULTS).to_string();
                    block(ui, segal_cpui::style!(theme, "w-full p-md"), Role::Status, &words, |ui| {
                        segal_cpui::view!(ui, theme, {
                            <text class="text-secondary w-full">{&words}</text>
                        });
                    });
                    return;
                }
                let name = tr!(search_text::RESULTS).to_string();
                block(ui, segal_cpui::style!(theme, "w-full"), Role::ListBox, &name, |ui| {
                    ui.scroll().w_fill().max_h(limit).p(theme.spacing.xsmall).children(|ui| {
                        let mut previous = None;
                        for entry in results {
                            if let SearchResult::Setting { entry: setting, .. } = entry {
                                if previous != Some(setting.page) {
                                    segal_cpui::view!(ui, theme, {
                                        <row class="w-full px-sm py-[3] items-center">
                                            {
                                                segal_cpui::view!(ui, theme, {
                                                    <text class="w-full text-description text-secondary">{setting.page.label()}</text>
                                                });
                                                if previous.is_none() {
                                                    segal_cpui::view!(ui, theme, {
                                                        <text class="text-description text-secondary">{tr!(search_text::MATCH_COUNT, count = results.len())}</text>
                                                    });
                                                }
                                            }
                                        </row>
                                    });
                                    previous = Some(setting.page);
                                }
                            } else {
                                previous = None;
                            }
                            let is_selected = selected == Some(entry.id());
                            let row = ui.key(entry.id(), |ui| result_row(ui, theme, entry, &query, is_selected));
                            if row.hovered() {
                                hovered = Some(entry.id());
                            }
                            if row.clicked() {
                                picked = Some(*entry);
                            }
                            if is_selected && ui.input().keys.iter().any(|key| matches!(key, Key::Down | Key::Up)) {
                                ui.scroll_into_view(&row);
                            }
                        }
                    });
                });
                // Announce the active result to assistive technology while keyboard focus stays
                // in the search field (CPUI's public API does not expose aria-selected).
                if let Some(entry) = selected.and_then(|id| results.iter().find(|entry| entry.id() == id)) {
                    let mut active = entry.label_text();
                    if let SearchResult::Setting { required: Some(required), .. } = entry {
                        active.push(' ');
                        active.push_str(&tr!(search_text::REQUIRES, name = required.label_text()).to_string());
                    }
                    ui.canvas(Sizing::FILL, 0.0).aria_role(Role::Status).aria_label(&active).paint(|_| {});
                }
            });
        self.results_rect = panel.rect();
        // Update selection on hover only when the pointer moves onto a different row, so a
        // stationary pointer does not pull keyboard Down/Up selection back.
        let pointer = ui.pointer();
        let pointer_moved = pointer.is_some() && pointer != self.results_pointer;
        self.results_pointer = pointer;
        if pointer_moved && hovered != self.results_hovered {
            if let Some(id) = hovered {
                if self.selected != Some(id) {
                    self.selected = Some(id);
                    ui.request_repaint();
                }
            }
            self.results_hovered = hovered;
        } else if hovered.is_none() {
            self.results_hovered = None;
        }
        if let Some(entry) = picked {
            self.open_result(entry);
            ui.request_repaint();
        }
    }

    /// The field of a narrow frame, `width` wide beside the search: it shows the page open and
    /// opens the menu. The menu stands over the page until a page is picked, Escape is pressed in
    /// it or the field is pressed again.
    fn page_field(&mut self, ui: &mut Ui<'_>, cx: &FrameContext<'_>, width: f32) {
        let theme = cx.theme;
        let p = theme.palette;
        let name = tr!(menu_text::SIDE_MENU_LABEL).to_string();
        let full = self.page.label().to_string();
        let (label, _) = split_feature_label(&full);
        let mut open = self.menu_open;
        let base = ui.theme();
        let height = base.control_height;
        let clear = |color: Color| color.alpha(0.0);
        let unpainted = Theme { muted: clear(base.muted), secondary: clear(base.secondary), border: p.field_border, ..base };
        let field = ui.stack().w(width).h(height).rounded(base.radius).bg(p.surface).hover(|style| style.bg(p.secondary_hover));
        let button = field.children(|ui| {
            ui.canvas(Sizing::FILL, height).paint(|painter| {
                let (width, height) = painter.size();
                let font = Font::ui(theme.typography.body);
                let icon = (16.0 * scale(theme).max(1.0)).round().min(height);
                let end = width - ROW_PADDING - icon;
                let words = middle_ellipsis(label, (end - 2.0 * ROW_PADDING).max(0.0), |words| painter.measure(font, words));
                painter.text(font, (ROW_PADDING, ((height - theme.typography.body * 1.35) * 0.5).round()), &words, p.text);
                let arrow = if open { IconName::ChevronUp } else { IconName::ChevronDown };
                painter.icon(arrow, Rect::new(end, ((height - icon) * 0.5).round(), icon, icon), p.secondary_text);
            });
            ui.with_theme(unpainted, |ui| {
                // A toggle has no width of its own to set, so the column stretches it over the field.
                ui.column().w_fill().items_stretch().children(|ui| {
                    ui.toggle(&mut open, "").outline().aria_label(&name).aria_value(&full).tooltip(&name).response()
                })
            })
        });
        if std::mem::take(&mut self.focus_menu_button) {
            ui.focus(&button);
        }
        self.menu_area.keys |= button.focused();
        self.menu_area.entry = Some(button);
        let escaped = button.focused() && self.menu_open && ui.input().preedit.is_empty() && ui.take_key(Key::Escape);
        if button.changed() || escaped {
            self.menu_open = !self.menu_open;
            // The keyboard starts from the page open, as in a list that a button drops.
            self.focus_open_row = self.menu_open;
            // The menu opens at the top of what scrolls, and the page begins there without it.
            self.to_top = true;
            ui.request_repaint();
        }
    }

    /// The menu beside the page: the pages in their groups with the uses among them, then "More
    /// pages". Returns where it is.
    fn menu(&mut self, ui: &mut Ui<'_>, cx: &FrameContext<'_>, usage: &Usage) -> Rect {
        let theme = cx.theme;
        let gap = theme.spacing.small;
        let column = ui.column().w_fill();
        let column = if cx.in_scroll { column } else { column.h_fill() };
        let (focused, response) = column.children_with_response(|ui| {
            // Top hairline mirrors the bottom hairline so scrolled items clip cleanly below a
            // defined edge instead of colliding raw with the search field.
            if !cx.in_scroll {
                segal_cpui::view!(ui, theme, {
                    <separator />
                });
            }
            let (menu_left, menu_right) = self.menu_insets(theme);
            let focused = if cx.in_scroll {
                ui.column().w_fill().pl(menu_left).pr(menu_right).children(|ui| self.menu_items(ui, cx, usage, false))
            } else {
                ui.stack().fill().children(|ui| {
                    let ((focus, rows), area) = ui.scroll().fill().pt(gap).pb(gap).pl(menu_left).pr(menu_right).children_with_response(|ui| {
                        ui.column().w_fill().children_with_response(|ui| self.menu_items(ui, cx, usage, false))
                    });
                    segal_cpui::setting_surface::scroll_edges(ui, theme.palette.rail, &area, &rows);
                    focus
                })
            };
            // The line says that the rows above it scroll on.
            segal_cpui::view!(ui, theme, {
                <separator />
            });
            focused | ui.column().w_fill().pl(menu_left).pr(menu_right).py(gap).children(|ui| self.setup_entry(ui, theme))
        });
        self.menu_area.keys |= focused;
        response.rect()
    }

    /// The menu over the page of a narrow frame, while its button has it open. Returns where it is.
    fn open_menu(&mut self, ui: &mut Ui<'_>, cx: &FrameContext<'_>, usage: &Usage) -> Rect {
        let theme = cx.theme;
        let columns = cx.width >= MENU_COLUMNS_BASE * scale(theme);
        let mut focused = false;
        let card = ui.column().w_fill().p(theme.spacing.small).gap(theme.spacing.small).bg(theme.palette.surface);
        let (_, response) = card.rounded(theme.radii.group).children_with_response(|ui| {
            focused = self.menu_items(ui, cx, usage, columns);
            segal_cpui::view!(ui, theme, {
                <separator />
            });
            focused |= self.setup_entry(ui, theme);
        });
        self.menu_area.keys |= focused;
        if focused && self.menu_open && ui.input().preedit.is_empty() && ui.take_key(Key::Escape) {
            self.menu_open = false;
            self.to_top = true;
            self.focus_menu_button = true;
            ui.request_repaint();
        }
        response.rect()
    }

    /// The content of the menu. `columns`: the pages of the app and those the uses choose stand
    /// side by side. Returns whether one of its controls has the keyboard.
    fn menu_items(&mut self, ui: &mut Ui<'_>, cx: &FrameContext<'_>, usage: &Usage, columns: bool) -> bool {
        let theme = cx.theme;
        // Every control of the menu that takes the keyboard, in the order Tab goes through them.
        let mut stops: Vec<Response> = Vec::new();
        let shown = usage.menu_pages(self.page, self.more_pages);
        let tucked = usage.tucked_count(self.page);
        let open = self.page;
        let news = self.news.clone();
        let mut open_row: Option<Response> = None;
        let mut current = self.page;
        let mut toggle_more = false;
        let name = tr!(menu_text::SIDE_MENU_LABEL).to_string();
        let gap = theme.spacing.small + theme.spacing.xsmall;
        let style = if columns { Style::row().w_fill().items_start().gap(gap) } else { Style::column().w_fill().gap(gap) };
        block(ui, style, Role::Navigation, &name, |ui| {
            let mut groups = |ui: &mut Ui<'_>, menu: &[(PageGroup, &[PageId])]| {
                for (group, pages) in menu {
                    if *group == FIRST_NODE_GROUP {
                        // It chooses among the pages under it, not the ones above.
                        ui.column().w_fill().gap(theme.spacing.xsmall).children(|ui| self.usage_selector(ui, cx, usage, &mut stops));
                    }
                    let in_group: Vec<PageId> = pages.iter().copied().filter(|page| shown.contains(page)).collect();
                    // A group left without a page is left out: no heading stands over nothing.
                    if in_group.is_empty() {
                        continue;
                    }
                    let heading = group.label().to_string();
                    block(ui, Style::column().w_fill().gap(ROW_GAP), Role::Group, &heading, |ui| {
                        menu_heading(ui, theme, &heading);
                        for page in &in_group {
                            let full = page.label().to_string();
                            // The short name in brackets stays in the tooltip and the accessible name.
                            let (name, _) = split_feature_label(&full);
                            let Summary { words, attention } = summary(*page, cx.config, &news);
                            let row = MenuRow { icon: page.icon(), name, full: &full, value: Some(&words), attention, action: None };
                            let row = ui.key(page.id(), |ui| {
                                if self.menu_open {
                                    // The pop-up closes on selection.
                                    return menu_row(ui, theme, &mut current, *page, row);
                                }
                                self.selection.row(ui, theme, *page == open, |ui, moving| {
                                    let mut colors = *theme;
                                    if moving {
                                        colors.palette.selected = colors.palette.rail;
                                    }
                                    menu_row(ui, &colors, &mut current, *page, row)
                                })
                            });
                            stops.push(row);
                            if *page == open {
                                open_row = Some(row);
                            }
                        }
                    });
                }
                if menu.last().is_some_and(|(group, _)| Some(*group) == MENU.last().map(|(last, _)| *last)) && tucked > 0 {
                    let words = if self.more_pages {
                        tr!(menu_text::MORE_PAGES_HIDE).to_string()
                    } else {
                        tr!(menu_text::MORE_PAGES, number = tucked).to_string()
                    };
                    let icon = if self.more_pages { IconName::ChevronUp } else { IconName::ChevronDown };
                    let hint = tr!(menu_text::MORE_PAGES_HINT).to_string();
                    let row = MenuRow { icon: icon.into(), name: &words, full: &words, value: None, attention: false, action: Some(&hint) };
                    stops.push(menu_row(ui, theme, &mut toggle_more, true, row));
                }
            };
            if columns {
                let first = MENU.iter().position(|(group, _)| *group == FIRST_NODE_GROUP).unwrap_or(MENU.len());
                for part in [&MENU[..first], &MENU[first..]] {
                    ui.column().w_fill().gap(gap).children(|ui| groups(ui, part));
                }
            } else {
                groups(ui, &MENU);
            }
        });
        if toggle_more {
            // Shown or not, it is not saved and changes no setting.
            self.more_pages = !self.more_pages;
            ui.request_repaint();
        }
        // A page opened from elsewhere (the search, the host): its row comes into view, so the
        // menu shows where the user is.
        if self.menu_page != Some(open) {
            self.menu_page = Some(open);
            if let Some(row) = open_row {
                ui.scroll_into_view(&row);
            }
        }
        if std::mem::take(&mut self.focus_open_row)
            && let Some(row) = open_row
        {
            ui.focus(&row);
        }
        let picked = current != self.page || open_row.is_some_and(|row| row.clicked());
        if picked && (self.menu_open || current != self.page) {
            // The row the keyboard was on goes away with the menu.
            self.focus_menu_button = self.menu_open;
            self.to_top = true;
            self.open_page(current);
            self.menu_page = Some(current);
            ui.request_repaint();
        }
        if open_row.is_some() {
            self.menu_area.entry = open_row;
        }
        stops.iter().any(Response::focused)
    }

    /// The permanent quiet entry at the menu's foot, outside what scrolls: it reopens First-run
    /// setup from any page, even after closing or completing it. Returns whether it has the
    /// keyboard.
    fn setup_entry(&mut self, ui: &mut Ui<'_>, theme: &SegalTheme) -> bool {
        let words = tr!(astarot_i18n::keys::first_run_setup::TITLE).to_string();
        let hint = tr!(astarot_i18n::keys::cpui::first_run::SIDEBAR_HINT).to_string();
        let mut pressed = false;
        let row = MenuRow { icon: IconName::Settings.into(), name: &words, full: &words, value: None, attention: false, action: Some(&hint) };
        let response = menu_row(ui, theme, &mut pressed, true, row);
        if pressed {
            self.open_first_run = true;
            // The list has done its part: it is closed when the setup is left.
            self.menu_open = false;
            ui.request_repaint();
        }
        response.focused()
    }

    /// The row that names the uses picked and, under it while open, the two lists: where the
    /// app is used and what for. Its controls that take the keyboard are added to `stops`.
    fn usage_selector(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &FrameContext<'_>,
        usage: &Usage,
        stops: &mut Vec<Response>,
    ) {
        let theme = cx.theme;
        let summary = match usage.picked() {
            Some(picked) => {
                let separator = tr!(usage_presets::LIST_SEPARATOR).to_string();
                let names: Vec<String> = picked.iter().map(|purpose| purpose.label().to_string()).collect();
                tr!(usage_presets::SUMMARY, environment = usage.environment.label().to_string(), names = names.join(&separator))
                    .to_string()
            }
            None => tr!(astarot_i18n::keys::common::LOADING).to_string(),
        };
        let name = tr!(astarot_i18n::keys::cpui::USAGE_BUTTON, names = &summary).to_string();
        let title = tr!(usage_presets::TITLE).to_string();
        let open = self.usage_open && usage.purposes.is_some();
        let help = tr!(astarot_i18n::keys::cpui::USAGE_HELP).to_string();
        let mut pressed = false;
        let row = MenuRow { icon: IconName::Filter.into(), name: &title, full: &name, value: Some(&summary), attention: false, action: Some(&help) };
        let response = menu_row(ui, theme, &mut pressed, true, row);
        stops.push(response);
        if pressed && usage.purposes.is_some() {
            self.usage_open = !self.usage_open;
            self.show_usage_lists = self.usage_open;
            ui.request_repaint();
        }
        if open {
            let (_, lists) = ui.column().w_fill().px(ROW_PADDING).gap(theme.spacing.xsmall).children_with_response(|ui| {
                self.usage_lists(ui, cx, usage, stops);
            });
            if std::mem::take(&mut self.show_usage_lists) {
                ui.scroll_into_view(&lists);
            }
        }
    }

    /// The two lists of the uses: where the app is used and what for.
    fn usage_lists(&mut self, ui: &mut Ui<'_>, cx: &FrameContext<'_>, usage: &Usage, stops: &mut Vec<Response>) {
        let theme = cx.theme;
        let Some(picked) = usage.picked() else {
            return;
        };

        // Where the app is used: one of three, above what it is used for.
        let mut environment = usage.environment;
        let title = tr!(usage_presets::ENVIRONMENT_TITLE).to_string();
        block(ui, segal_cpui::style!(theme, "w-full gap-xs"), Role::RadioGroup, &title, |ui| {
            list_title(ui, theme, &title);
            for choice in Environment::ALL {
                let words = choice.label().to_string();
                // The words stand beside the button, where they wrap inside the menu.
                let (response, row) = ui.row().w_fill().gap(theme.spacing.small).items_start().children_with_response(|ui| {
                    let button = ui.radio(&mut environment, choice, "").aria_label(&words);
                    let response = button.tooltip(choice.description()).response();
                    stops.push(response);
                    segal_cpui::view!(ui, theme, {
                        <text class="w-full">{&words}</text>
                    });
                    response
                });
                if row.clicked() && !response.clicked() {
                    environment = choice;
                    ui.focus(&response);
                    ui.request_repaint();
                }
            }
        });
        if environment != usage.environment {
            if usage::save_environment(cx.config, usage.environment, environment) {
                self.usage_written = true;
            }
            ui.request_repaint();
        }

        let mut toggled: Option<Purpose> = None;
        let title = tr!(usage_presets::PURPOSE_TITLE).to_string();
        block(ui, segal_cpui::style!(theme, "w-full gap-xs"), Role::Group, &title, |ui| {
            list_title(ui, theme, &title);
            for purpose in Purpose::ALL {
                let mut checked = picked.contains(&purpose);
                // The last use picked stays: something is always picked.
                let last = checked && picked.len() == 1;
                let words = purpose.label().to_string();
                let (response, row) = ui.row().w_fill().gap(theme.spacing.small).items_start().children_with_response(|ui| {
                    let response = ui
                        .checkbox(&mut checked, "")
                        .aria_label(&words)
                        .tooltip(purpose.description())
                        .disabled(last)
                        .response();
                    stops.push(response);
                    if response.changed() {
                        toggled = Some(purpose);
                    }
                    let color = if last { theme.palette.description_text } else { theme.palette.text };
                    ui.text(&words).w_fill().text_color(color);
                    response
                });
                if !last && row.clicked() && !response.clicked() {
                    toggled = Some(purpose);
                    ui.focus(&response);
                    ui.request_repaint();
                }
            }
        });
        if let Some(purpose) = toggled {
            let next = usage::toggle_purpose(Some(picked), purpose);
            if usage::save_purposes(cx.config, picked, &next) {
                self.usage_written = true;
            }
            ui.request_repaint();
        }
    }

    /// Finish Tab navigation and scroll anchoring after the host has drawn its shared scroll area.
    pub fn end_host_scroll(&mut self, ui: &mut Ui<'_>, area: &Response) {
        self.page_stops.end_in(ui, area);
        let reset = std::mem::take(&mut self.anchor_reset);
        self.page_anchor.end_in(ui, area, reset);
    }

    /// The page open now: its heading and what `content` draws, under the menu while a narrow
    /// frame has it open. Returns where the page and that menu are.
    fn page_area(
        &mut self,
        ui: &mut Ui<'_>,
        cx: &FrameContext<'_>,
        usage: &Usage,
        actions: &mut dyn FnMut(&mut Ui<'_>),
        notices: &mut dyn FnMut(&mut Ui<'_>),
        content: &mut dyn FnMut(&mut Ui<'_>, &mut PageUi<'_>),
    ) -> (Rect, Rect) {
        let theme = cx.theme;
        let page = self.page;
        // Switching to a page starts a fresh watch so the page reads every slice it shows even if
        // a change happened while another page was open (including when search or the menu
        // switched the page earlier in this same frame).
        if self.shown_page != Some(page) {
            self.shown_page = Some(page);
            self.watch = Watch::new();
            self.page_stops.forget();
        } else if self.moved {
            self.page_stops.moved();
        }
        let changed = cx.core.map_or(Changed::NOTHING, |link| self.watch.poll(link));
        let to_top = std::mem::take(&mut self.to_top);
        self.anchor_reset = to_top;
        let menu_open = self.menu_open;
        let side = page_side(theme, cx.width);
        let gap = theme.spacing.medium;
        let width = (page_width(theme, cx.width) - 2.0 * side).min(setting_content_max_width(theme)).max(0.0);
        // The name has another id in the other layout, as the controls of the page have.
        let mut on_name = if self.moved && self.on_name == OnName::Yes { OnName::Coming } else { self.on_name };
        // The page's name stays in place over what scrolls, with the host's controls at its end.
        let mut head = |ui: &mut Ui<'_>| {
            let height = ui.theme().control_height.max((theme.typography.title * 1.4).ceil());
            let row = ui.row().w_fill().min_h(height).gap(theme.spacing.small).items_center();
            // Without room for both, the controls go under the name rather than out of the window.
            // The controls keep their size at a UI scaling under 100%.
            let row = if width < HEAD_ROW_BASE * scale(theme).max(1.0) { row.flex_wrap().justify_end() } else { row };
            row.children(|ui| {
                // The page's own name, the bracket included, which assistive technology reads as
                // the heading.
                let heading = ui.stack().w_fill().children(|ui| {
                    let heading = ui
                        .heading(page.label())
                        .w_fill()
                        .text_size(theme.typography.title)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.palette.text)
                        .response();
                    on_name = land_on_name(ui, page, on_name);
                    heading
                });
                if to_top && cx.in_scroll && !menu_open {
                    // The host's scroll area: the page's head comes into view.
                    ui.scroll_into_view(&heading);
                }
                if matches!(page, PageId::Translation | PageId::Transcription | PageId::TalkAi) {
                    let hint = astarot_i18n::keys::cpui::settings::translation::KEY_ENTER.to_string();
                    crate::resources_page::info(ui, theme, &page.label().to_string(), &hint);
                }
                actions(ui);
            });
            notices(ui);
        };
        let mut body = |this: &mut Self, ui: &mut Ui<'_>| {
            pass_over(&mut this.held, ui);
            // Each page keeps the state of its own widgets.
            ui.key(("settings-page", page.id()), |ui| {
                let mut page_ui = PageUi {
                    id: page,
                    theme: *theme,
                    width,
                    usage,
                    core: cx.core,
                    changed,
                    advanced_open: &mut this.advanced_open,
                    folds_open: &mut this.folds_open,
                    reveal: &mut this.reveal,
                    stops: &mut this.page_stops,
                    held: &mut this.held,
                    anchors: &mut this.page_anchor,
                    has_content: false,
                    waiting_for_content: false,
                    in_row: false,
                    drawn_sections: this.record_drawn.then_some(&mut this.drawn_sections),
                    drawn_rows: this.record_drawn.then_some(&mut this.drawn_rows),
                };
                page_ui.stops.begin();
                page_ui.anchors.begin();
                content(ui, &mut page_ui);
            });
            // If the page did not draw the target section (e.g. an absent or unimplemented
            // section), drop the reveal so it does not stay stuck.
            if this.reveal.is_some_and(|reveal| reveal.entry.page == page && reveal.focus) {
                this.reveal = None;
            }
        };
        let mut menu = Rect::default();
        // The name, the notices and the content share one column, in the middle of a wide pane. A
        // row too long for it does not take the name and the mute beside it out of the pane.
        let column = |ui: &mut Ui<'_>, gap: f32, content: &mut dyn FnMut(&mut Ui<'_>)| {
            ui.column().w(width).gap(gap).children(|ui| content(ui));
        };
        if cx.in_scroll {
            let pane = ui.column().w(page_width(theme, cx.width)).px(side).py(TOP).items_center();
            let (_, response) = pane.children_with_response(|ui| {
                column(ui, gap, &mut |ui| {
                    if menu_open {
                        menu = self.open_menu(ui, cx, usage);
                    }
                    head(ui);
                    body(self, ui);
                });
            });
            self.on_name = on_name;
            return (response.rect(), menu);
        }
        let (area, outer) = ui.column().w(page_width(theme, cx.width)).h_fill().children_with_response(|ui| {
            // The menu over the page takes the page's name down with it.
            if !menu_open {
                let top = ui.column().w_fill().px(side).pt(TOP).pb(theme.spacing.small).items_center();
                top.children(|ui| column(ui, theme.spacing.xsmall, &mut head));
            }
            ui.scroll().fill().children_with_response(|ui| {
                let rest = ui.column().w_fill().px(side).pt(theme.spacing.small).pb(2.0 * TOP).items_center();
                rest.children(|ui| column(ui, gap, &mut |ui| {
                    if menu_open {
                        menu = self.open_menu(ui, cx, usage);
                        head(ui);
                    }
                    body(self, ui);
                }));
            }).1
        });
        self.on_name = on_name;
        self.page_stops.end_in(ui, &area);
        let reset = std::mem::take(&mut self.anchor_reset);
        self.page_anchor.end_in(ui, &area, reset);
        if to_top {
            // A page opens from its top, as the Tauri UI resets the scroll position.
            ui.set_scroll_offset(&area, 0.0);
        }
        (outer.rect(), menu)
    }
}

/// The page being drawn, handed to the closure of [`SettingsFrame::show`].
pub struct PageUi<'f> {
    id: PageId,
    theme: SegalTheme,
    width: f32,
    usage: &'f Usage,
    core: Option<&'f CoreLink>,
    changed: Changed,
    advanced_open: &'f mut HashSet<PageId>,
    folds_open: &'f mut HashSet<(PageId, &'static str)>,
    reveal: &'f mut Option<Reveal>,
    stops: &'f mut TabStops,
    held: &'f mut Option<(Key, Duration)>,
    anchors: &'f mut ScrollAnchor,
    has_content: bool,
    waiting_for_content: bool,
    /// Whether a [row](Self::row) is being drawn: a row in it is part of it.
    in_row: bool,
    drawn_sections: Option<&'f mut HashSet<(PageId, &'static str)>>,
    drawn_rows: Option<&'f mut HashSet<(PageId, String)>>,
}

/// Takes the repeats of a key held since [`PageUi::hand_over`], before the page sees them. A
/// pause or another key says that it was let go.
fn pass_over(held: &mut Option<(Key, Duration)>, ui: &mut Ui<'_>) {
    let Some((key, seen)) = *held else { return };
    let now = ui.elapsed();
    if now.saturating_sub(seen) >= REPEAT_GAP
        || ui.input().pressed
        || ui.input().keys.iter().any(|other| *other != key)
    {
        *held = None;
    } else if ui.take_key(key) {
        *held = Some((key, now));
    }
}

/// A place of its own for the keyboard, which reads the name of the setting a result led to.
fn landing_place(ui: &mut Ui<'_>, entry: &SettingEntry) -> Response {
    ui.canvas(Sizing::FILL, 1.0).focusable().aria_role(Role::Group).aria_label(entry.label_text()).paint(|_| {})
}

/// The same over the name of a page a link opened, while the keyboard is there.
fn land_on_name(ui: &mut Ui<'_>, page: PageId, on_name: OnName) -> OnName {
    if on_name == OnName::No {
        return on_name;
    }
    let place = ui.row().absolute().inset(0).children(|ui| {
        ui.canvas(Sizing::FILL, Sizing::FILL).focusable().aria_role(Role::Group).aria_label(page.label()).paint(|_| {})
    });
    if on_name == OnName::Coming {
        ui.focus(&place);
    } else if !place.focused() {
        return OnName::No;
    }
    OnName::Yes
}

impl<'f> PageUi<'f> {
    /// The page to draw.
    pub fn id(&self) -> PageId {
        self.id
    }

    /// The widest the page's content gets now. What a container measured is a frame old.
    pub fn width(&self) -> f32 {
        self.width
    }

    /// The uses picked, for a page that folds the parts they do not need.
    pub fn usage(&self) -> &Usage {
        self.usage
    }

    /// The link to the running core, when the host has one.
    pub fn core(&self) -> Option<&'f CoreLink> {
        self.core
    }

    /// The slices of the core's state that changed since the frame before; every slice the first
    /// time a page is shown, including after switching back to it from another page. Nothing
    /// without a link.
    pub fn changed(&self) -> Changed {
        self.changed
    }

    /// Whether a section, a fold or the notice of [`PageUi::pending`] was drawn.
    pub fn has_content(&self) -> bool {
        self.has_content
    }

    /// A part of the page that settings of [`SETTINGS`] name as their section. A search result
    /// that leads to one of them brings the part into view, marks it for a moment and moves the
    /// keyboard to its head, so that the next Tab reaches its first control.
    pub fn section<R>(
        &mut self,
        ui: &mut Ui<'_>,
        name: &'static str,
        body: impl FnOnce(&mut Ui<'_>, &mut PageUi<'f>) -> R,
    ) -> R {
        self.has_content = true;
        if let Some(drawn) = &mut self.drawn_sections {
            drawn.insert((self.id, name));
        }
        let theme = self.theme;
        let id = self.id;
        let led_here = |reveal: &Reveal| reveal.entry.page == id && reveal.entry.section == name;
        let marked = self.reveal.as_ref().is_some_and(|reveal| led_here(reveal) && reveal.marked);
        // Where the keyboard lands: a place of its own before the part, declared only while a
        // result leads here, which reads the setting's name.
        let landing = self.reveal.as_ref().filter(|reveal| led_here(reveal) && reveal.landing && !reveal.at_row)
            .map(|reveal| ui.key(("settings-landing", name), |ui| landing_place(ui, reveal.entry)));
        // The section body may reveal a newly loaded item in this very frame.
        // Observe focus loss first, except when the initial focus is still pending.
        if let (Some(landing), Some(reveal)) = (&landing, self.reveal.as_mut()) {
            if !reveal.focus && !landing.focused() {
                reveal.landing = false;
            }
        }
        self.waiting_for_content = false;
        let (result, response) = ui.key(("settings-section", name), |ui| {
            // Notices, groups and buttons of a part stand as far apart as the parts themselves.
            let container = ui.column().w_fill().gap(theme.spacing.medium);
            let container = if marked {
                container.p(theme.spacing.xsmall).rounded(theme.radii.group).ring(2.0, theme.palette.focus)
            } else {
                container
            };
            container.children_with_response(|ui| body(ui, self))
        });
        self.anchors.add(&response, AnchorKind::Section);
        if let Some(reveal) = self.reveal.as_mut().filter(|reveal| led_here(reveal)) {
            if !self.waiting_for_content && std::mem::take(&mut reveal.scroll) {
                self.anchors.reveal(&response);
            }
            // Unless a control of the part took the keyboard itself ([`PageUi::reveal_target`]).
            if let Some(landing) = landing.filter(|_| reveal.landing && !reveal.at_row) {
                if std::mem::take(&mut reveal.focus) {
                    ui.focus(&landing);
                }
            }
        }
        result
    }

    /// Whether the user is led to `setting` in this frame, by a search result or a shortcut: the
    /// moment to open what it is behind. True until its section comes into view.
    pub(crate) fn arrives_at(&self, setting: &str) -> bool {
        self.reveal.is_some_and(|reveal| reveal.entry.id == setting && reveal.scroll)
    }

    /// A loading placeholder has no useful scroll destination. Reveal the first
    /// loaded item once, unless the user already moved away from the landing.
    pub(crate) fn reveal_item(&mut self, ui: &mut Ui<'_>, id: &str, first: Option<&Response>, loading: bool) {
        let Some(reveal) = self.reveal.as_mut().filter(|r| r.entry.id == id && r.scroll) else { return };
        if !reveal.landing || ui.input().scroll != 0.0 {
            reveal.scroll = false;
        } else if let Some(item) = first {
            self.anchors.reveal(item);
            reveal.scroll = false;
        } else {
            self.waiting_for_content = loading;
        }
    }

    /// A setting's row, or its parts with `gap` between them. A search result that leads to the
    /// setting while its control takes no keyboard ([`PageUi::reveal_target`]) shows the row, with
    /// what it says of that, and not the head of its section, which can be a page away. The
    /// keyboard waits at the head of the row, so that Tab goes on from there.
    pub fn row<R>(
        &mut self,
        ui: &mut Ui<'_>,
        setting: &str,
        gap: f32,
        body: impl FnOnce(&mut Ui<'_>, &mut PageUi<'f>) -> R,
    ) -> R {
        let outer = !std::mem::replace(&mut self.in_row, true);
        if let Some(drawn) = &mut self.drawn_rows {
            drawn.insert((self.id, setting.to_owned()));
        }
        let led_here = |reveal: &&mut Reveal| outer && reveal.entry.id == setting && reveal.landing;
        // The name keeps the row the same one while rows over it come and go as the page is read.
        // CPUI scrolls to no control that is disabled, so what is shown is what holds it.
        let ((result, landing), response) = ui.key(("settings-row", setting), |ui| {
            ui.column().w_fill().children_with_response(|ui| {
                let landing = self.reveal.as_mut().filter(led_here).map(|reveal| {
                    let landing = ui.key("settings-landing", |ui| landing_place(ui, reveal.entry));
                    reveal.landing = !reveal.at_row || landing.focused();
                    landing
                });
                (ui.column().w_fill().gap(gap).children(|ui| body(ui, self)), landing)
            })
        });
        self.in_row = !outer;
        // Unless the control took the keyboard itself.
        if let (Some(landing), Some(reveal)) = (landing, self.reveal.as_mut().filter(led_here)) {
            let newly_at_row = !std::mem::replace(&mut reveal.at_row, true);
            if newly_at_row {
                reveal.focus = false;
                ui.focus(&landing);
            }
            if std::mem::take(&mut reveal.scroll) || newly_at_row {
                self.anchors.reveal(&response);
            }
        }
        result
    }

    /// Tells the frame of a control of the page that takes the keyboard, in Tab order, so that
    /// Tab reaches it also while it is scrolled out of view ([`TabStops`]). A control named
    /// with [`Self::reveal_target`] is told already; this is for the others of its row, and
    /// for controls no setting names. Leave a disabled control out.
    pub fn tab_stop(&mut self, control: &Response) {
        self.stops.add(control);
    }

    /// Holds back the repeats of the key that just pressed a control, until the key is let go,
    /// when the control that will take the keyboard is drawn on a later frame.
    pub fn hold_repeat(&mut self, ui: &mut Ui<'_>) {
        let key = [Key::Space, Key::Enter].into_iter().find(|key| ui.input().keys.contains(key));
        *self.held = key.map(|key| (key, ui.elapsed()));
    }

    /// Gives the keyboard to the button `control`, from one that goes away when it is pressed:
    /// left there, the keyboard is lost. The key that pressed it may still be held, and its
    /// repeats do not press `control`.
    pub fn hand_over(&mut self, ui: &mut Ui<'_>, control: &Response) {
        self.hold_repeat(ui);
        ui.focus(control);
    }

    /// Keeps `part` in view through a change that lays the page out again while the user works
    /// on it, such as the UI size.
    pub(crate) fn keep_in_view(&mut self, part: &Response) {
        self.anchors.reveal(part);
    }

    /// Registers a stable item container inside the page as a scroll anchor so banners or status
    /// readouts appearing/disappearing above it do not shift it on screen. Set `active` for an
    /// item the user is actively downloading or applying.
    pub fn scroll_anchor(&mut self, item: &Response, active: bool) {
        self.anchors.add(item, if active { AnchorKind::ActiveItem } else { AnchorKind::Item });
    }

    /// Tells the frame which control sets a setting of [`SETTINGS`]: when a search result leads
    /// to the setting, this control takes the keyboard and comes into view, as the first field
    /// of a setting does in the Tauri UI. Call it inside the setting's [section](Self::section),
    /// right after the control is declared. The control is a [Tab stop](Self::tab_stop) too.
    /// A control that could not be changed when the result led here takes the keyboard once it
    /// can, unless the user has moved it since.
    pub fn reveal_target(&mut self, ui: &mut Ui<'_>, setting: &str, control: &Response) {
        self.stops.add(control);
        if let Some(drawn) = &mut self.drawn_rows {
            drawn.insert((self.id, setting.to_owned()));
        }
        let Some(reveal) = self.reveal.as_mut().filter(|reveal| reveal.entry.id == setting) else {
            return;
        };
        let waits_at_the_head = std::mem::take(&mut reveal.landing);
        if std::mem::take(&mut reveal.focus) || waits_at_the_head {
            ui.focus(control);
        }
        // An accordion may spend several passes at the same clipped height
        // before it starts growing. Keep its focused result visible through
        // the opening, but yield as soon as the user scrolls or tabs away.
        if reveal.entry.advanced && reveal.marked && control.focused() {
            let input = ui.input();
            if input.scroll != 0.0 || input.touch_scroll || input.down || !input.keys.is_empty() {
                reveal.marked = false;
            } else {
                ui.scroll_into_view(control);
            }
        }
        if std::mem::take(&mut reveal.scroll) || waits_at_the_head {
            self.anchors.reveal(control);
        }
    }

    /// The settings a page keeps for later, set once for a way of using the app and then left
    /// alone, behind the "More settings" fold. It starts closed; the frame keeps whether it is
    /// open for each page, and a search result that leads inside opens it. Returns what `body`
    /// returns, or `None` while closed.
    pub fn advanced<R>(
        &mut self,
        ui: &mut Ui<'_>,
        body: impl FnOnce(&mut Ui<'_>, &mut PageUi<'f>) -> R,
    ) -> Option<R> {
        self.has_content = true;
        let theme = self.theme;
        let title = tr!(common_text::ADVANCED_SECTION).to_string();
        let mut open = self.advanced_open.contains(&self.id);
        let result = page_fold(ui, &theme, &title, &mut open, |ui| body(ui, self));
        if open {
            self.advanced_open.insert(self.id);
        } else {
            self.advanced_open.remove(&self.id);
        }
        result
    }

    /// Another fold of the page, titled `title` and told apart by `key`. It starts closed, and
    /// the frame keeps whether it is open. Returns what `body` returns, or `None` while closed.
    pub(crate) fn disclose(&mut self, ui: &mut Ui<'_>, sections: &[&'static str], title: &str, active: bool, body: impl FnOnce(&mut Ui<'_>, &mut PageUi<'f>)) {
        let key = sections[0];
        if active {
            body(ui, self);
            return;
        }
        if self.reveal.as_ref().is_some_and(|r| r.entry.page == self.id && sections.contains(&r.entry.section) && r.scroll) {
            self.folds_open.insert((self.id, key));
        }
        self.fold(ui, key, title, body);
    }

    pub fn fold<R>(
        &mut self,
        ui: &mut Ui<'_>,
        key: &'static str,
        title: &str,
        body: impl FnOnce(&mut Ui<'_>, &mut PageUi<'f>) -> R,
    ) -> Option<R> {
        self.has_content = true;
        let theme = self.theme;
        let place = (self.id, key);
        let mut open = self.folds_open.contains(&place);
        let result = ui.key(("settings-fold", key), |ui| page_fold(ui, &theme, title, &mut open, |ui| body(ui, self)));
        if open {
            self.folds_open.insert(place);
        } else {
            self.folds_open.remove(&place);
        }
        result
    }

    /// Says that the settings of this page are not ready yet: for a page this screen has no
    /// content for.
    pub fn pending(&mut self, ui: &mut Ui<'_>) {
        self.has_content = true;
        status_readout(ui, &self.theme, ReadoutTone::Info, &tr!(frame_text::PAGE_PENDING).to_string());
    }
}

/// A fold that stands on a page as its cards do: its name begins where their rows begin.
fn page_fold<R>(ui: &mut Ui<'_>, theme: &SegalTheme, title: &str, open: &mut bool, body: impl FnOnce(&mut Ui<'_>) -> R) -> Option<R> {
    let card = ui.column().w_fill().px(theme.spacing.small).bg(theme.palette.surface).rounded(theme.radii.group);
    card.children(|ui| fold(ui, theme, title, open, |ui| {
        ui.column().w_fill().py(theme.spacing.small).gap(theme.spacing.medium).children(body)
    }))
}

fn scale(theme: &SegalTheme) -> f32 {
    theme.ui_scaling_percent as f32 / 100.0
}

/// How wide the menu's column is beside the page in a frame `width` wide. Its words do not get
/// smaller than the smallest UI size draws them, and nor does it.
fn menu_width(theme: &SegalTheme, width: f32) -> f32 {
    let base = if is_wide(theme, width) { MENU_WIDTH_BASE } else { MENU_WIDTH_TIGHT_BASE };
    (base * words_scale(theme)).round()
}

fn is_wide(theme: &SegalTheme, width: f32) -> bool {
    width >= WIDE_BASE * scale(theme)
}

/// Whether a frame `width` wide has no room for the menu beside the page.
pub fn is_narrow(theme: &SegalTheme, width: f32) -> bool {
    width < menu_width(theme, width) + PAGE_MIN_WIDTH_BASE * scale(theme)
}

/// How wide the page is in a frame `width` wide, its padding included.
fn page_width(theme: &SegalTheme, width: f32) -> f32 {
    if is_narrow(theme, width) { width } else { width - menu_width(theme, width) - 1.0 }
}

/// The room at each side of the page in a frame `width` wide.
fn page_side(theme: &SegalTheme, width: f32) -> f32 {
    if is_narrow(theme, width) {
        crate::node_graph::pane_inset(theme)
    } else if is_wide(theme, width) {
        PAGE_SIDE
    } else {
        PAGE_SIDE_TIGHT
    }
}

fn contains(rect: Rect, (x, y): (f32, f32)) -> bool {
    rect.w > 0.0 && rect.h > 0.0 && x >= rect.x && x < rect.x + rect.w && y >= rect.y && y < rect.y + rect.h
}

/// A container that assistive technology is told the role and the name of, which CPUI's own
/// containers do not carry.
struct Block<F> {
    style: Style,
    body: F,
}

impl<F: FnOnce(&mut Ui<'_>)> Widget for Block<F> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        ui.container(self.style).children_with_response(self.body).1
    }
}

/// Declares `body` in a container of `style` that is read as `role`, named `label`. Returns what
/// `body` returns and the container's response.
pub(crate) fn block<R>(
    ui: &mut Ui<'_>,
    style: Style,
    role: Role,
    label: &str,
    body: impl FnOnce(&mut Ui<'_>) -> R,
) -> (R, Response) {
    let mut result = None;
    let body = |ui: &mut Ui<'_>| result = Some(body(ui));
    let response = ui.add(Block { style, body }).aria_role(role).aria_label(label).response();
    (result.expect("a block declares its content"), response)
}

/// The quiet name over a group of the menu's rows, in line with their icons.
fn menu_heading(ui: &mut Ui<'_>, theme: &SegalTheme, name: &str) {
    ui.row().w_fill().min_h((24. * scale(theme)).round()).px(ROW_PADDING).items_center().children(|ui| {
        ui.text(name)
            .text_size((theme.typography.description - scale(theme)).max(12. * scale(theme)))
            .text_color(theme.palette.description_text)
            .truncate();
    });
}

/// The quiet title over one of the lists of the uses.
fn list_title(ui: &mut Ui<'_>, theme: &SegalTheme, title: &str) {
    ui.text(title)
        .text_size(theme.typography.description)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.palette.secondary_text);
}

// Setup is a dialog available on every page. It has no setting to scroll to.
#[derive(Clone, Copy)]
enum SearchResult {
    Setup,
    Setting {
        entry: &'static SettingEntry,
        required: Option<&'static SettingEntry>,
    },
}

impl SearchResult {
    fn id(self) -> &'static str {
        match self {
            Self::Setup => "first_run_setup",
            Self::Setting { entry, .. } => entry.id,
        }
    }

    fn label_text(self) -> String {
        match self {
            Self::Setup => astarot_i18n::keys::first_run_setup::TITLE.to_string(),
            Self::Setting { entry, .. } => entry.label_text(),
        }
    }
}

fn matches_setup(query: &str) -> bool {
    use astarot_i18n::keys::{cpui::first_run, first_run_setup, node_graph::sidebar};
    let Some(query) = search::normalized_query(query) else { return false };
    [first_run_setup::TITLE, first_run::SETUP_SEARCH_TERMS, sidebar::SHOW_SETUP]
        .iter()
        .any(|key| search::searchable(&key.to_string()).contains(&query) || search::searchable(key.reference_text()).contains(&query))
}

// A locked result leads to the prerequisite, never toggling it on the user's behalf.
fn prerequisite(entry: &SettingEntry, usage: &Usage) -> Option<&'static SettingEntry> {
    if (entry.page == PageId::TalkAi || matches!(entry.id, "experimental_features.talk_ai_proxy" | "experimental_features.talk_ai_codex")
        || matches!(entry.section, sections::HOTKEYS_TALK | sections::HOTKEYS_PROXY)) && !usage.has_page(PageId::TalkAi) {
        SettingEntry::find("experimental_features.talk_ai_conversation")
    } else if matches!(entry.section, sections::HOTKEYS_PROXY | sections::TALK_AI_PROXY) && usage.features["talk_ai_proxy"] != true {
        SettingEntry::find("experimental_features.talk_ai_proxy")
    } else if entry.page == PageId::SavedPhrases && !usage.has_page(PageId::SavedPhrases) {
        SettingEntry::find("experimental_features.saved_phrases")
    } else if entry.section == sections::TRANSLATION_EXTERNAL_CLI && usage.features["external_cli_translation"] != true {
        SettingEntry::find("experimental_features.external_cli_translation")
    } else {
        None
    }
}

/// Keep the first matching phrase visible even when it occurs late in a description.
fn excerpt(words: &str, query: &str) -> String {
    let parts = search::highlight_parts(words, query);
    if let Some(&(prefix, false)) = parts.first() && parts.len() > 1 && prefix.chars().count() > 12 {
        let start = prefix.char_indices().rev().nth(5).map_or(0, |(at, _)| at);
        return format!("…{}", &words[start..]);
    }
    words.to_owned()
}

fn result_row(ui: &mut Ui<'_>, theme: &SegalTheme, entry: &SearchResult, query: &str, selected: bool) -> Response {
    let label = entry.label_text();
    let p = theme.palette;
    let small = theme.typography.description;
    let style = Style::column().w_fill().px(theme.spacing.small).py(4.5 * scale(theme))
        .rounded(theme.radii.small).bg(if selected { p.secondary_hover } else { p.secondary_hover.alpha(0.) });
    let (_, response) = block(ui, style, Role::ListBoxOption, &label, |ui| {
        let SearchResult::Setting { entry, required } = *entry else {
            marked_text(ui, theme, &label, query, theme.typography.body, p.text);
            ui.text(tr!(astarot_i18n::keys::cpui::first_run::SIDEBAR_HINT)).w_fill().truncate().text_size(small);
            return;
        };
        let scope = match entry.section {
            sections::TRANSCRIPTION_MIC => Some(search_text::SOURCE_MIC),
            sections::TRANSCRIPTION_SPEAKER => Some(search_text::SOURCE_SPEAKER),
            _ => None,
        };
        segal_cpui::view!(ui, theme, {
            <row class="w-full gap-[4] items-center">
                {
                    marked_text(ui, theme, &label, query, theme.typography.body, p.text);
                    if let Some(scope) = scope {
                        ui.row().px(5).rounded(small).border(1., p.border).children(|ui| {
                            ui.text(scope.to_string()).text_size(small).text_color(p.secondary_text);
                        });
                    }
                }
            </row>
        });
        let full = entry.description.or_else(|| entry.texts.iter().copied().find(|key| {
            search::highlight_parts(&key.to_string(), query).iter().any(|(_, hit)| *hit)
        })).or_else(|| entry.texts.first().copied())
            .map(|key| search::without_variables(&key.to_string())).unwrap_or_else(|| entry.page.label().to_string());
        let short = match entry.id {
            "transcription.engine" => Some(search_text::ENGINE_SUMMARY),
            "transcription.mic_phrase_timeout" => Some(search_text::MIC_WAIT),
            "transcription.speaker_phrase_timeout" => Some(search_text::SPEAKER_WAIT),
            "transcription.speaker_record_timeout" | "transcription.mic_record_timeout" => Some(search_text::RECORD_LIMIT),
            _ => None,
        };
        let parent = required.or_else(|| entry.parent());
        let warning = parent.is_some() || entry.id == "transcription.server";
        // Keep a match that would otherwise disappear, and never hide prerequisites or stop warnings.
        let matches = |words: &str| search::highlight_parts(words, query).iter().any(|(_, hit)| *hit);
        let explained_by_heading = matches(&label) || matches(&entry.page.label().to_string());
        if !warning && entry.id != "transcription.engine" && (explained_by_heading || !matches(&full)) {
            return;
        }
        let words = if let Some(parent) = parent {
            tr!(search_text::REQUIRES, name = parent.label_text()).to_string()
        } else if warning {
            search_text::STOP_ASR.to_string()
        } else if let Some(summary) = short.map(|key| key.to_string()).filter(|s| {
            search::highlight_parts(s, query).iter().any(|(_, hit)| *hit) || !search::highlight_parts(&full, query).iter().any(|(_, hit)| *hit)
        }) {
            summary
        } else {
            excerpt(&full, query)
        };
        segal_cpui::view!(ui, theme, {
            <row class="w-full items-center gap-[4]">
                {
                    if warning { ui.icon(IconName::Warning).size(small).text_color(p.state_warning); }
                    marked_text(ui, theme, &words, query, small, if warning { p.state_warning } else { p.description_text });
                }
            </row>
        });
    });
    response
}

/// `text` with the places where `query` stands in it drawn in the accent color.
fn marked_text(ui: &mut Ui<'_>, theme: &SegalTheme, text: &str, query: &str, size: f32, color: cpui::Color) {
    let parts = search::highlight_parts(text, query);
    ui.rich_text::<()>(|runs| {
        for (part, hit) in &parts {
            let run = runs.text(part);
            if *hit {
                run.text_color(theme.palette.primary).font_bold();
            } else {
                run.text_color(color);
            }
        }
    })
    .text_size(size)
    .truncate()
    .w_fill();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_match_stays_in_the_search_excerpt() {
        let words = "これは前半には見つからない設定の説明です。音声を選びます。";
        let snippet = excerpt(words, "音声");
        assert!(snippet.starts_with('…') && snippet.contains("音声"));
        assert_eq!(excerpt(words, "前半"), words);
    }

    #[test]
    fn a_catalog_loaded_as_focus_moves_does_not_scroll_back_to_the_first_card() {
        use cpui::{App, Context, Offscreen};

        struct Catalog {
            frame: SettingsFrame,
            loaded: bool,
            move_focus: bool,
            /// The passes since the models were loaded.
            passes: usize,
            offset: f32,
            card_y: f32,
        }
        impl App for Catalog {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let other = ui.button("Other control").response();
                if self.move_focus {
                    ui.focus(&other);
                }
                let frame = &mut self.frame;
                let mut page = PageUi {
                    id: PageId::AdvancedSettings,
                    theme: SegalTheme::lilac(),
                    width: 800.0,
                    usage: &Usage {
                        purposes: None, environment: Environment::Both,
                        features: serde_json::Value::Null, surfaced: vec![],
                    },
                    core: None,
                    changed: Changed::NOTHING,
                    advanced_open: &mut frame.advanced_open,
                    folds_open: &mut frame.folds_open,
                    reveal: &mut frame.reveal,
                    stops: &mut frame.page_stops,
                    held: &mut frame.held,
                    anchors: &mut frame.page_anchor,
                    has_content: false,
                    waiting_for_content: false,
                    in_row: false,
                    drawn_sections: None,
                    drawn_rows: None,
                };
                let (_, area) = ui.scroll().fill().children_with_response(|ui| {
                    // A row over the card takes two lines a pass after the models were loaded.
                    self.passes += usize::from(self.loaded);
                    ui.column().h(if self.passes > 1 && !self.move_focus { 800 } else { 600 }).children(|_| {});
                    page.section(ui, sections::MODEL_DOWNLOADS, |ui, page| {
                        let card = self.loaded.then(|| ui.button("First card").response());
                        self.card_y = card.map_or(0.0, |card| card.rect().y);
                        page.reveal_item(ui, "models.catalog", card.as_ref(), !self.loaded);
                    });
                });
                frame.page_anchor.end_in(ui, &area, false);
                self.offset = ui.scroll_offset(&area);
            }
        }

        for move_focus in [false, true] {
            let mut app = Catalog { frame: SettingsFrame::new(), loaded: false, move_focus: false, passes: 0, offset: 0.0, card_y: 0.0 };
            assert!(app.frame.open_setting("models.catalog"));
            let mut ctx = Context::new(cpui::Theme::dark());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(400., 300., 1.).unwrap();
            let _ = ctx.frame(&mut target, &mut app);
            assert!(app.frame.reveal.unwrap().scroll);
            let before = app.offset;
            app.loaded = true;
            app.move_focus = move_focus;
            let _ = ctx.frame(&mut target, &mut app);
            let _ = ctx.frame(&mut target, &mut app);
            assert_eq!(app.offset > before, !move_focus, "focus moved: {move_focus}");
            assert!(move_focus || (0.0..300.0).contains(&app.card_y), "the card is in view: y={}", app.card_y);
            assert!(!app.frame.reveal.unwrap().scroll);
        }
    }

    #[test]
    fn setup_search_accepts_local_names_and_the_english_label() {
        let _lang = astarot_i18n::testing::use_language("ja");
        for query in ["初回設定", "初期設定", " セットアップ ", "初回案内", "ＳＥＴＵＰ", "Show setup card"] {
            assert!(matches_setup(query), "{query}");
        }
        assert!(!matches_setup("  "));
        assert!(!matches_setup("音声認識"));
    }

    /// A setting a page keeps in its "More settings" fold. No page of this screen has one yet.
    static KEPT_FOR_LATER: SettingEntry = SettingEntry {
        id: "made_up.kept_for_later",
        page: PageId::Tts,
        section: "made_up",
        label: frame_text::PAGE_PENDING,
        description: None,
        texts: &[],
        names: &[],
        under: None,
        advanced: true,
        label_arg: None,
    };

    #[test]
    fn a_result_inside_more_settings_opens_the_fold_around_it() {
        let mut frame = SettingsFrame::new();
        frame.query = "words".to_owned();
        frame.results_open = true;
        assert!(!frame.is_advanced_open(PageId::Tts));
        frame.reveal_entry(&KEPT_FOR_LATER);
        assert_eq!(frame.page(), PageId::Tts);
        assert!(frame.is_advanced_open(PageId::Tts), "the fold around the setting is open");
        assert_eq!(frame.revealed_setting().map(|entry| entry.id), Some("made_up.kept_for_later"));
        // The search is put away.
        assert_eq!(frame.query(), "");
        assert!(!frame.results_open);

        // Another page drops the mark; the fold stays as it was left.
        frame.open_page(PageId::Rvc);
        assert!(frame.revealed_setting().is_none());
        assert!(frame.is_advanced_open(PageId::Tts));
        assert!(!frame.is_advanced_open(PageId::Rvc));
    }

    #[test]
    fn the_frame_opens_on_the_first_page_with_everything_closed() {
        let frame = SettingsFrame::new();
        assert_eq!(frame.page(), PageId::Appearance);
        assert_eq!(frame.query(), "");
        assert!(!frame.shows_more_pages());
        assert!(PageId::all().all(|page| !frame.is_advanced_open(page)));
        assert!(frame.revealed_setting().is_none());
    }
}