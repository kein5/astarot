//! Keeps Tab going through the controls of a scroll area.
//!
//! CPUI reveals existing controls on Tab. A page can also insert a new control
//! while its neighbour has focus, before the new control has a measured rectangle.
//! These pages record their controls in order on each pass.
//!
//! - Pointer clicks never pre-scroll another stop into view: scrolling on mouse press would move
//!   the clicked button out from under the cursor before release and drop the click.
//! - When a newly inserted unmeasured control takes the place next to a keyboard-focused stop, it
//!   is scrolled into view once its rectangle is measured so the following Tab finds it.
//! - When Tab was pressed on one of them and CPUI still passed the next one over (it came after
//!   the keyboard arrived, or the pointer scrolled it away), the keyboard is put on it.
//!
//! A screen whose every control is a stop is [closed](TabStops::closed): there Tab also goes
//! round from the last stop to the first and back, and a Tab that enters the stops lands on
//! their first, or on their last on the way back, wherever the area is scrolled to.
//!
//! It scrolls only when Tab moves focus or a newly inserted neighbour becomes measurable next to a
//! keyboard-focused stop, not on pointer press or every frame, so the pointer can click and scroll
//! the area without interference.

use std::time::Duration;

use cpui::{Id, Key, Response, Ui};

/// The controls of one scroll area, and where the keyboard last was among them.
#[derive(Debug, Default)]
pub struct TabStops {
    stops: Vec<Response>,
    /// The stop that had the keyboard in the last frame: its place, itself, the way the
    /// keyboard came to it, and the neighbour that was brought into view for it.
    last: Option<Last>,
    /// Where the Tab that was just pressed is to land, checked once CPUI has moved the keyboard.
    expected: Option<Expected>,
    /// The frame, by its time, whose Tab was taken: a frame is built more than once.
    tab_taken: Option<Duration>,
    /// Whether every control of the area is a stop.
    closed: bool,
    /// The place of the stop that hands its keyboard over in this frame, and how many stops
    /// there were ([`TabStops::moved`]).
    handed: Option<(usize, usize)>,
    /// The stop that had the keyboard last, also after it went elsewhere.
    left: Option<Id>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Last {
    at: usize,
    stop: Id,
    back: bool,
    neighbour: Option<Id>,
    /// Whether focus reached `stop` via keyboard or programmatic focus rather than a pointer click.
    keyboard: bool,
    /// Retry the reveal once the newly added neighbour has a measured rectangle.
    awaiting_layout: bool,
}

/// Where a Tab is to land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expected {
    /// On this stop: the one after, or before, the stop Tab was pressed on.
    Stop(Id),
    /// On the first stop: Tab entered the stops from outside.
    First,
    /// On the last stop: Shift+Tab entered the stops from outside.
    Last,
}

impl TabStops {
    pub fn new() -> Self {
        Self::default()
    }

    /// Says that every control of the area that takes the keyboard is a stop. Tab then goes
    /// round among the stops, and enters them at their first or their last.
    #[must_use]
    pub fn closed(mut self) -> Self {
        self.closed = true;
        self
    }

    /// Says that this frame draws the same stops in other containers, where each has a new id:
    /// the stop that had the keyboard hands it to the one in its place. Call it before
    /// [`begin`](Self::begin).
    pub fn moved(&mut self) {
        self.handed = self.last.map(|last| (last.at, self.stops.len()));
    }

    /// Where the keyboard comes back to these stops: the one it was on last, or the first.
    pub fn entry(&self) -> Option<Response> {
        let left = self.stops.iter().find(|stop| Some(stop.id()) == self.left);
        left.or(self.stops.first()).copied()
    }

    /// The stops are other ones from now on, such as those of another page.
    pub fn forget(&mut self) {
        self.left = None;
    }

    /// Starts a frame: the stops are declared again, in Tab order.
    pub fn begin(&mut self) {
        self.stops.clear();
    }

    /// Adds the next control in Tab order. Only controls that take the keyboard are stops: a
    /// disabled one is left out by its screen, so that the stop after it is the next enabled one.
    pub fn add(&mut self, control: &Response) {
        self.stops.push(control.clone());
    }

    /// The stop that has the keyboard in this frame.
    pub fn keyboard(&self) -> Option<&Response> {
        self.stops.iter().find(|stop| stop.focused())
    }

    /// Use the last layout, as Response::rect does. The viewport excludes padding.
    pub fn end_in(&mut self, ui: &mut Ui<'_>, area: &Response) -> bool {
        let viewport = ui.scroll_metrics(area).map_or(0.0, |metrics| metrics.viewport);
        self.end(ui, Some(viewport))
    }

    /// Ends a frame whose stops stand in no one scroll area, as those of a dialog and a button
    /// outside it: CPUI would give Tab to the controls between them, so each Tab is moved here,
    /// also the one that enters closed stops or goes round their end. Moved with the key, the
    /// focus has its ring. CPUI draws none for a focus that a later pass corrects.
    pub fn end_apart(&mut self, ui: &mut Ui<'_>) -> bool {
        self.end(ui, None)
    }

    /// `viewport` is the height of the area of the stops, unless they stand [apart](Self::end_apart).
    fn end(&mut self, ui: &mut Ui<'_>, viewport: Option<f32>) -> bool {
        let count = self.stops.len();
        let mut at = self.stops.iter().position(Response::focused);
        let fresh_tab = ui.input().keys.contains(&Key::Tab) && self.tab_taken != Some(ui.elapsed());

        // With another number of stops, the one in that place may be another control.
        if let Some((place, before)) = self.handed.take()
            && before == count
        {
            ui.focus(&self.stops[place]);
            ui.request_repaint();
            at = Some(place);
        }
        // The Tab of an earlier pass: CPUI has moved the keyboard by now. Where it passed the
        // stop over that was to take it, the keyboard is put there.
        if !fresh_tab && let Some(expected) = self.expected.take() {
            let target = match expected {
                Expected::Stop(id) => self.stops.iter().position(|stop| stop.id() == id),
                Expected::First => (count > 0).then_some(0),
                Expected::Last => count.checked_sub(1),
            };
            // In an area with other controls among the stops, a Tab that landed on none of the
            // stops may be on one of those, and is left there.
            let landed_elsewhere = at.is_none() && !self.closed;
            if let Some(target) = target.filter(|target| at != Some(*target) && !landed_elsewhere) {
                ui.focus(&self.stops[target]);
                ui.scroll_into_view(&self.stops[target]);
                ui.request_repaint();
                at = Some(target);
            }
        }
        let measured = |i: usize| self.stops[i].rect().h > 0.0;
        // CPUI finds the next control itself, however far it is scrolled away, and also one that is
        // no stop, such as the bar of a fold between two of them. It does not know one without a
        // layout, nor that the stops of a dialog follow each other.
        let unseen = |from: usize, to: usize| viewport.is_none() || !measured(from) || !measured(to);
        // When the other download buttons become disabled, the stop after Cancel can
        // be several screens away. Never scroll Cancel away to prepare for a possible
        // Tab.
        let far = |from: usize, to: usize| {
            let Some(viewport) = viewport else { return true };
            let a = self.stops[from].rect();
            let b = self.stops[to].rect();
            // A newly inserted button has no layout yet. Revealing it now can
            // scroll the focused select away before CPUI knows their distance.
            if !measured(from) || !measured(to) {
                return true;
            }
            // CPUI Context::reveal_plan leaves 8 logical pixels at each edge.
            const MARGIN: f32 = 8.0;
            (a.y + a.h).max(b.y + b.h) - a.y.min(b.y) + 2.0 * MARGIN > viewport
        };
        if fresh_tab {
            self.tab_taken = Some(ui.elapsed());
            let back = ui.input().shift;
            let round = self.closed && viewport.is_none();
            let next = match at {
                Some(from) => step(from, back, count, round)
                    // The first measured rectangle can still be outside the viewport:
                    // CPUI has not yet applied the reveal requested below.
                    .filter(|to| unseen(from, *to) || self.last.is_some_and(|last| {
                        last.awaiting_layout && last.stop == self.stops[from].id() && last.neighbour == Some(self.stops[*to].id())
                    })),
                None if round && back => count.checked_sub(1),
                None => (round && count > 0).then_some(0),
            };
            if let Some(to) = next {
                // request_focus checks for keyboard input before take_key removes it.
                // It also reveals the target. A second reveal would scroll twice.
                ui.focus(&self.stops[to]);
                ui.take_key(Key::Tab);
                ui.request_repaint();
                self.expected = None;
                return true;
            }
            self.expected = match at {
                Some(at) => step(at, back, count, self.closed).map(|next| Expected::Stop(self.stops[next].id())),
                None if self.closed && count > 0 => Some(if back { Expected::Last } else { Expected::First }),
                None => None,
            };
        }

        let Some(at) = at else {
            self.last = None;
            return false;
        };
        let stop = self.stops[at].id();
        self.left = Some(stop);
        let arrived = self.last.is_none_or(|last| last.stop != stop);
        let pointer_active = ui.input().pressed || ui.input().down;
        // Track whether focus arrived via keyboard/programmatic focus rather than a pointer press.
        // Scrolling a neighbour into view on pointer press moves the clicked control out from under
        // the pointer before release and drops the click; pointer-focused controls must also not
        // pull the scroll area when sibling controls later enable or appear.
        let keyboard = match self.last {
            Some(last) if !arrived => last.keyboard && !pointer_active,
            _ => !pointer_active && !ui.input().released,
        };
        // The way the keyboard came: kept while it stays on the same control.
        let back = match self.last {
            Some(last) if last.stop == stop => last.back,
            Some(last) => last.at > at,
            None => false,
        };
        let neighbour = step(at, back, count, false);
        let neighbour_id = neighbour.map(|index| self.stops[index].id());
        // CPUI 0.4.0 reveals existing off-screen controls on Tab itself; do not pre-scroll the
        // next stop on focus arrival. Only reveal a newly inserted unmeasured neighbour (such as a
        // Restart button appearing beneath a keyboard-focused control) once its rectangle is known.
        let inserted = !arrived
            && keyboard
            && self.last.is_some_and(|last| last.neighbour != neighbour_id)
            && neighbour.is_some_and(|i| !measured(i));
        let awaiting_layout = keyboard
            && (inserted
                || (self.last.is_some_and(|last| last.awaiting_layout && last.neighbour == neighbour_id)
                    && neighbour.is_some_and(|i| !measured(at) || !measured(i))));
        let measured_now = keyboard
            && !pointer_active
            && self.last.is_some_and(|last| last.awaiting_layout && last.neighbour == neighbour_id)
            && !awaiting_layout;
        if awaiting_layout {
            ui.request_repaint();
        } else if measured_now
            && let Some(index) = neighbour
        {
            ui.scroll_into_view(&self.stops[if far(at, index) { at } else { index }]);
        }
        self.last = Some(Last { at, stop, back, neighbour: neighbour_id, keyboard, awaiting_layout });
        true
    }
}

/// The stop one step from `at` among `count` stops: the one after it, or the one before it going
/// `back`. At the end it moved towards there is none, unless the stops go `round`.
fn step(at: usize, back: bool, count: usize, round: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    if back {
        at.checked_sub(1).or_else(|| round.then(|| count - 1).filter(|last| *last != at))
    } else {
        Some(at + 1).filter(|next| *next < count).or_else(|| round.then_some(0).filter(|first| *first != at))
    }
}

#[cfg(test)]
mod tests {
    use super::step;

    #[test]
    fn the_next_stop_is_the_one_after_and_the_one_before_on_the_way_back() {
        assert_eq!(step(0, false, 4, false), Some(1));
        assert_eq!(step(1, false, 4, false), Some(2));
        assert_eq!(step(3, false, 4, false), None, "nothing after the last stop");
        assert_eq!(step(2, true, 4, false), Some(1));
        assert_eq!(step(0, true, 4, false), None, "nothing before the first stop");
    }

    #[test]
    fn stops_that_go_round_join_the_last_to_the_first() {
        assert_eq!(step(3, false, 4, true), Some(0));
        assert_eq!(step(0, true, 4, true), Some(3));
        assert_eq!(step(1, false, 4, true), Some(2), "in the middle nothing changes");
        assert_eq!(step(0, false, 1, true), None, "a single stop has no other to go to");
        assert_eq!(step(0, true, 1, true), None);
        assert_eq!(step(0, false, 0, true), None);
    }

    #[test]
    fn restart_below_the_viewport_is_revealed_after_layout_and_reachable_even_on_an_early_tab() {
        use cpui::{App, Context, Key, Offscreen, Ui};

        #[derive(Default)]
        struct Page {
            stops: super::TabStops,
            focus_font: bool,
            restart: bool,
        }

        impl App for Page {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().children(|ui| {
                    self.stops.begin();
                    let (_, area) = ui.scroll().w_fill().h(200).children_with_response(|ui| {
                        ui.column().h(156).children(|_| {});
                        let font = ui.button("Font").response();
                        if std::mem::take(&mut self.focus_font) {
                            ui.focus(&font);
                        }
                        self.stops.add(&font);
                        if self.restart {
                            ui.column().h(20).children(|_| {});
                            self.stops.add(&ui.button("Restart").response());
                        }
                        ui.column().h(300).children(|_| {});
                    });
                    self.stops.end_in(ui, &area);
                    // A visible control outside this page would otherwise take Tab.
                    let _ = ui.button("Outside").response();
                });
            }
        }

        for frames_before_tab in [0, 1, 2, 4] {
            let mut page = Page { focus_font: true, ..Page::default() };
            let mut ctx = Context::new(cpui::Theme::dark());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut page);
            }
            page.restart = true;
            for _ in 0..frames_before_tab {
                let _ = ctx.frame(&mut target, &mut page);
            }
            if frames_before_tab == 4 {
                let tree = ctx.accessibility();
                for name in ["Font", "Restart"] {
                    let (id, node) = tree.nodes.iter().find(|(_, n)| n.label() == Some(name)).unwrap();
                    assert_eq!(*id == tree.focus, name == "Font");
                    let rect = node.bounds().unwrap();
                    assert!(rect.y0 >= 8.0 && rect.y1 <= 192.0, "{name}: {rect:?}");
                }
            }
            ctx.input.push_key(Key::Tab);
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut page);
            }
            let tree = ctx.accessibility();
            let (_, node) = tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap();
            assert_eq!(node.label(), Some("Restart"), "frames before Tab: {frames_before_tab}");
        }
    }

    #[test]
    fn a_moved_stop_hands_the_keyboard_to_the_one_in_its_place_unless_their_number_changed() {
        use cpui::{App, Context, Offscreen, Ui};

        #[derive(Default)]
        struct Page {
            stops: super::TabStops,
            focus_cancel: bool,
            deeper: bool,
            moved: bool,
            names: Vec<&'static str>,
        }

        impl App for Page {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                if std::mem::take(&mut self.moved) {
                    self.stops.moved();
                }
                self.stops.begin();
                let (_, area) = ui.scroll().fill().children_with_response(|ui| {
                    let mut buttons = |ui: &mut Ui<'_>| {
                        for name in &self.names {
                            let button = ui.button(*name).response();
                            if *name == "Cancel" && std::mem::take(&mut self.focus_cancel) {
                                ui.focus(&button);
                            }
                            self.stops.add(&button);
                        }
                    };
                    if self.deeper {
                        ui.column().children(buttons);
                    } else {
                        buttons(ui);
                    }
                });
                self.stops.end_in(ui, &area);
            }
        }

        let before = vec!["Review", "Cancel", "API"];
        for (after, expected) in [(before.clone(), Some("Cancel")), (vec!["Review", "Delete", "Cancel", "API"], None)] {
            let mut page = Page { focus_cancel: true, names: before.clone(), ..Page::default() };
            let mut ctx = Context::new(cpui::Theme::dark());
            ctx.set_window_focused(true);
            let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
            let focused = |ctx: &Context| {
                let tree = ctx.accessibility();
                tree.nodes.iter().find(|(id, _)| *id == tree.focus).and_then(|(_, node)| node.label().map(str::to_owned))
            };
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut page);
            }
            assert_eq!(focused(&ctx).as_deref(), Some("Cancel"));
            (page.deeper, page.moved, page.names) = (true, true, after.clone());
            for _ in 0..3 {
                let _ = ctx.frame(&mut target, &mut page);
            }
            assert_eq!(focused(&ctx).as_deref(), expected, "{after:?}");
        }
    }

    #[test]
    fn a_download_keeps_cancel_in_view_until_tab_crosses_the_disabled_rows() {
        // The two buttons and 13 disabled rows span 480 px. With 10 rows they span
        // 384 px, just too tall for a 396 px viewport with two 8 px reveal margins.
        for (rows, height) in [(13, 400), (10, 396), (30, 400)] {
            check_download(rows, height, false);
        }
    }

    #[test]
    fn a_distant_tab_stop_keeps_its_keyboard_ring_in_a_dialog() {
        check_download(30, 400, true);
    }

    fn check_download(rows: usize, height: i32, modal: bool) {
        use cpui::{App, Context, Key, Offscreen, Ui};

        struct List {
            stops: super::TabStops,
            rows: usize,
            height: i32,
            modal: bool,
            downloading: bool,
            focus_cancel: bool,
        }

        impl List {
            fn buttons(&mut self, ui: &mut Ui<'_>) {
                self.stops.begin();
                let first = ui.button(if self.downloading { "Cancel" } else { "Review" }).response();
                if std::mem::take(&mut self.focus_cancel) {
                    ui.focus(&first);
                }
                self.stops.add(&first);
                for _ in 0..self.rows {
                    let review = ui.button("Review").disabled(self.downloading).response();
                    if !self.downloading {
                        self.stops.add(&review);
                    }
                }
                self.stops.add(&ui.button("API").response());
            }
        }

        impl App for List {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                if self.modal {
                    if !ui.is_dialog_open("list") {
                        ui.open_dialog("list");
                    }
                    ui.dialog("list").children(|ui| {
                        ui.column().w_fill().children(|ui| self.buttons(ui));
                    });
                } else {
                    ui.column().fill().children(|ui| {
                        ui.column().h(100).children(|_| {});
                        let (_, area) = ui.scroll().w_fill().h(self.height).px(12).children_with_response(|ui| {
                            ui.column().h(8).children(|_| {});
                            self.buttons(ui);
                            ui.column().h(32).children(|_| {});
                        });
                        self.stops.end_in(ui, &area);
                    });
                }
            }
        }

        let mut app = List { stops: super::TabStops::new(), rows, height, modal, downloading: false, focus_cancel: false };
        let mut target = Offscreen::new(600.0, 600.0, 1.0).unwrap();
        let mut theme = cpui::Theme::dark();
        theme.ring = cpui::Color::hex(0xff00ff);
        let mut ctx = Context::new(theme);
        ctx.set_window_focused(true);
        let start = std::time::Instant::now();
        let mut time = start;
        let mut draw = |ctx: &mut Context, target: &mut Offscreen, app: &mut List| {
            for _ in 0..4 {
                time += std::time::Duration::from_millis(100);
                ctx.input.time = Some(time);
                let _ = ctx.frame(target, app);
            }
        };
        draw(&mut ctx, &mut target, &mut app);
        app.downloading = true;
        app.focus_cancel = true;
        for (index, expected) in ["Cancel", "API", "Cancel"].into_iter().enumerate() {
            draw(&mut ctx, &mut target, &mut app);
            let tree = ctx.accessibility();
            let node = &tree.nodes.iter().find(|(id, _)| *id == tree.focus).unwrap().1;
            assert_eq!(node.label(), Some(expected));
            let rect = node.bounds().unwrap();
            let (top, bottom) = if modal { (0.0, 600.0) } else { (108.0, 100.0 + f64::from(height) - 8.0) };
            assert!(rect.y0 >= top && rect.y1 <= bottom, "{expected} ({rows} rows): {rect:?}");
            if index > 0 {
                let shot = target.snapshot();
                let pixel = ((rect.y0 + rect.y1) / 2.0) as usize * shot.width as usize + rect.x0 as usize - 2;
                assert_eq!(shot.pixels[pixel] & 0xffffff, 0xff00ff, "ring on {expected} at {rect:?}");
            }
            ctx.input.shift = expected == "API";
            ctx.input.keys.push(Key::Tab);
        }
    }

    #[test]
    fn pointer_press_does_not_scroll_neighbour_or_drop_click() {
        use cpui::{App, Context, Offscreen, Ui};

        struct List {
            stops: super::TabStops,
            clicked: Vec<usize>,
            scroll_offset: f32,
        }

        impl App for List {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().children(|ui| {
                    self.stops.begin();
                    let (_, area) = ui.scroll().w_fill().h(200).children_with_response(|ui| {
                        for i in 0..8 {
                            ui.column().h(90).children(|_| {});
                            let btn = ui.button(format!("Item {i}")).response();
                            self.stops.add(&btn);
                            if btn.clicked() {
                                self.clicked.push(i);
                            }
                        }
                    });
                    self.stops.end_in(ui, &area);
                    self.scroll_offset = ui.scroll_offset(&area);
                });
            }
        }

        let mut app = List { stops: super::TabStops::new(), clicked: Vec::new(), scroll_offset: 0.0 };
        let mut ctx = Context::new(cpui::Theme::dark());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(400.0, 220.0, 1.0).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        // Item 0 sits in the lower half of the 200 px viewport while Item 1 sits below it.
        // Pressing Item 0 must not scroll Item 1 into view before release.
        let bounds = |ctx: &Context, label: &str| {
            ctx.accessibility()
                .nodes
                .into_iter()
                .find(|(_, n)| n.label() == Some(label))
                .and_then(|(_, n)| n.bounds())
                .unwrap()
        };
        let b0 = bounds(&ctx, "Item 0");
        let (x, y) = (((b0.x0 + b0.x1) / 2.0) as f32, ((b0.y0 + b0.y1) / 2.0) as f32);
        let offset_before = app.scroll_offset;
        ctx.input.pointer = Some((x, y));
        let _ = ctx.frame(&mut target, &mut app);
        (ctx.input.pressed, ctx.input.down) = (true, true);
        let _ = ctx.frame(&mut target, &mut app);
        assert_eq!(app.scroll_offset, offset_before, "pointer press must not scroll the area");
        assert_eq!(bounds(&ctx, "Item 0").y0, b0.y0, "pressed button must stay under the pointer");
        (ctx.input.released, ctx.input.down) = (true, false);
        let _ = ctx.frame(&mut target, &mut app);
        let _ = ctx.frame(&mut target, &mut app);
        assert_eq!(app.clicked, vec![0], "click must fire on release");
        assert_eq!(app.scroll_offset, offset_before, "click release must not scroll the area");
    }

    #[test]
    fn enabling_disabled_siblings_after_pointer_focus_does_not_scroll() {
        use cpui::{App, Context, Offscreen, Ui};

        struct List {
            stops: super::TabStops,
            busy: bool,
            scroll_offset: f32,
        }

        impl App for List {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.column().fill().children(|ui| {
                    self.stops.begin();
                    let (_, area) = ui.scroll().w_fill().h(200).children_with_response(|ui| {
                        let first = ui.button("Header").response();
                        self.stops.add(&first);
                        ui.column().h(170).children(|_| {});
                        let second = ui.button("Card").disabled(self.busy).response();
                        if !self.busy {
                            self.stops.add(&second);
                        }
                        ui.column().h(300).children(|_| {});
                    });
                    self.stops.end_in(ui, &area);
                    self.scroll_offset = ui.scroll_offset(&area);
                });
            }
        }

        let mut app = List { stops: super::TabStops::new(), busy: true, scroll_offset: 0.0 };
        let mut ctx = Context::new(cpui::Theme::dark());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(400.0, 220.0, 1.0).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        let b = ctx.accessibility().nodes.into_iter().find(|(_, n)| n.label() == Some("Header")).unwrap().1.bounds().unwrap();
        ctx.input.pointer = Some((((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32));
        let _ = ctx.frame(&mut target, &mut app);
        (ctx.input.pressed, ctx.input.down) = (true, true);
        let _ = ctx.frame(&mut target, &mut app);
        (ctx.input.released, ctx.input.down) = (true, false);
        let _ = ctx.frame(&mut target, &mut app);
        assert_eq!(app.scroll_offset, 0.0);

        // When the download finishes and Card re-enables below the viewport, scroll stays put.
        app.busy = false;
        for _ in 0..4 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        assert_eq!(app.scroll_offset, 0.0, "re-enabling siblings must not scroll after a pointer click");
    }

    #[test]
    fn a_dialogs_stop_shows_the_keyboard_also_when_tab_enters_and_goes_round() {
        use cpui::{App, Context, Key, Offscreen, Ui};

        const WIDTH: usize = 400;
        const ROW: usize = 60;
        const NAMES: [&str; 3] = ["Check", "Cancel", "Stop"];

        struct Dialog(super::TabStops);

        impl App for Dialog {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.begin();
                ui.column().fill().children(|ui| {
                    // The controls behind the dialog, which CPUI would give the Tab to.
                    ui.row().h(ROW as f32).children(|ui| {
                        ui.button("Behind");
                    });
                    for name in NAMES {
                        ui.row().h(ROW as f32).children(|ui| {
                            let control = ui.button(name).response();
                            self.0.add(&control);
                        });
                    }
                });
                self.0.end_apart(ui);
            }
        }

        let mut app = Dialog(super::TabStops::new().closed());
        let mut ctx = Context::new(cpui::Theme::dark());
        ctx.set_window_focused(true);
        let mut target = Offscreen::new(WIDTH as f32, (ROW * 4) as f32, 1.0).unwrap();
        let mut clock = std::time::Instant::now();
        // The rows of the picture, drawn once the ring has faded in or out.
        let mut rows = |ctx: &mut Context| -> Vec<Vec<u32>> {
            for _ in 0..40 {
                clock += std::time::Duration::from_millis(50);
                ctx.input.time = Some(clock);
                let _ = ctx.frame(&mut target, &mut app);
            }
            target.snapshot().pixels.chunks(WIDTH * ROW).map(<[u32]>::to_vec).collect()
        };
        let idle = rows(&mut ctx);
        for (shift, order) in [(false, [0, 1, 2, 0, 1]), (true, [0, 2, 1, 0, 2])] {
            for (press, at) in order.into_iter().enumerate() {
                ctx.input.shift = shift;
                ctx.input.push_key(Key::Tab);
                let now = rows(&mut ctx);
                let shown: Vec<_> = (0..4).filter(|row| now[*row] != idle[*row]).collect();
                assert_eq!(shown, [at + 1], "press {press}, back: {shift}");
            }
        }
    }
}
