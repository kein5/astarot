//! Keeps the visible content of a scroll area pinned when elements above it change height.
//!
//! When a notice, banner or status readout above the viewport appears or disappears (for example
//! after a model finishes downloading and is applied), CPUI keeps the raw scroll offset, which
//! shifts everything below upward or downward on screen. [`ScrollAnchor`] tracks a visible anchor
//! element inside the scroll area and adjusts the scroll offset by the anchor's layout delta
//! whenever the height above it changes while the user is not scrolling.

use cpui::{Id, Key, Response, Ui};

/// Priority of a registered scroll anchor within the viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AnchorKind {
    /// A broad section container (fallback when no finer item is visible).
    Section = 0,
    /// An individual card or row inside a section.
    Item = 1,
    /// A card or row currently being acted on (e.g. an active or recently started download).
    ActiveItem = 2,
}

#[derive(Debug, Clone, Copy)]
struct Tracked {
    id: Id,
    /// `anchor.rect().y - area.rect().y` at the last settled layout.
    rel_y: f32,
}

#[derive(Debug, Clone, Copy)]
struct LastArea {
    offset: f32,
    extent: f32,
    frame: (f32, f32),
}

/// Per-scroll-area anchor state. Call [`Self::begin`] before drawing the scrollable content,
/// [`Self::add`] for each stable anchor container drawn inside it, and [`Self::end_in`] after
/// the scroll area finishes.
#[derive(Debug, Default)]
pub struct ScrollAnchor {
    anchors: Vec<(Response, AnchorKind)>,
    tracked: Option<Tracked>,
    last: Option<LastArea>,
    /// Scroll offset we just requested (or observed changing), waiting one pass for `Response::rect`
    /// to reflect the new drawn scroll position.
    awaiting_draw: Option<f32>,
}

impl ScrollAnchor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a pass: anchor candidates are collected again from scratch.
    pub fn begin(&mut self) {
        self.anchors.clear();
    }

    /// Registers a stable container inside the scroll area as an anchor candidate.
    pub fn add(&mut self, item: &Response, kind: AnchorKind) {
        self.anchors.push((*item, kind));
    }

    /// Compensates for layout height changes above the anchored item, then picks the anchor for
    /// the next pass. Pass `reset = true` when the host intentionally moved the scroll position
    /// (page switch, scroll-to-top, search reveal, or Tab navigation).
    pub fn end_in(&mut self, ui: &mut Ui<'_>, area: &Response, reset: bool) {
        let anchors = std::mem::take(&mut self.anchors);
        let Some(metrics) = ui.scroll_metrics(area) else {
            self.clear();
            return;
        };
        let area_rect = area.rect();
        if area_rect.h <= 0.0 || reset {
            self.tracked = None;
            self.awaiting_draw = None;
            self.last = (area_rect.h > 0.0).then_some(LastArea {
                offset: metrics.offset,
                extent: metrics.extent,
                frame: (area_rect.w, metrics.viewport),
            });
            return;
        }
        let cur_frame = (area_rect.w, metrics.viewport);
        if self.last.is_some_and(|l| (l.frame.0 - cur_frame.0).abs() > 0.5 || (l.frame.1 - cur_frame.1).abs() > 0.5) {
            self.tracked = None;
            self.awaiting_draw = None;
            self.last = Some(LastArea { offset: metrics.offset, extent: metrics.extent, frame: cur_frame });
            return;
        }

        // One pass after a scroll offset change, `Response::rect()` still reports the position
        // laid out at the previous scroll offset. Skip comparison on this pass while keeping any
        // already-adjusted `tracked.rel_y` intact for consecutive-frame layout changes.
        if let Some(pending) = self.awaiting_draw.take() {
            let still_moving = (metrics.offset - pending).abs() > 0.01;
            if still_moving {
                self.tracked = None;
                self.awaiting_draw = Some(metrics.offset);
            }
            self.last = Some(LastArea { offset: metrics.offset, extent: metrics.extent, frame: cur_frame });
            return;
        }

        let input = ui.input();
        let user_scroll_input = input.scroll != 0.0
            || input.touch_scroll
            || input.down
            || input.keys.iter().any(|k| matches!(k, Key::Tab | Key::PageUp | Key::PageDown | Key::Home | Key::End));
        // On first layout a reveal can already have moved the offset while rects
        // still describe the unscrolled page. Do not pin a row from that stale layout.
        let offset_changed = (metrics.offset - self.last.map_or(0.0, |l| l.offset)).abs() > 0.01;
        let clamped_by_shrink = offset_changed
            && !user_scroll_input
            && self.last.is_some_and(|l| {
                metrics.offset < l.offset
                    && metrics.extent < l.extent
                    && (metrics.offset - metrics.max_offset()).abs() < 0.5
            });

        if offset_changed && !clamped_by_shrink {
            self.tracked = None;
            self.awaiting_draw = Some(metrics.offset);
            self.last = Some(LastArea { offset: metrics.offset, extent: metrics.extent, frame: cur_frame });
            return;
        }

        let drawn_offset = self.last.map_or(metrics.offset, |l| l.offset);
        if let Some(tracked) = self.tracked
            && drawn_offset > 0.0
            && let Some((resp, _)) = anchors.iter().find(|(resp, _)| resp.id() == tracked.id)
        {
            let rect = resp.rect();
            if rect.h > 0.0 {
                let cur_rel_y = rect.y - area_rect.y;
                let delta = cur_rel_y - tracked.rel_y;
                if delta.abs() > 0.5 {
                    let unclamped = drawn_offset + delta;
                    let target = unclamped.clamp(0.0, metrics.max_offset());
                    if (target - metrics.offset).abs() > 0.5 {
                        ui.set_scroll_offset(area, target);
                        self.awaiting_draw = Some(target);
                        self.tracked = Some(Tracked {
                            id: tracked.id,
                            rel_y: tracked.rel_y + (unclamped - target),
                        });
                        self.last = Some(LastArea { offset: target, extent: metrics.extent, frame: cur_frame });
                        return;
                    }
                    // Already at the clamped offset (e.g. near the bottom edge).
                    self.tracked = Some(Tracked {
                        id: tracked.id,
                        rel_y: cur_rel_y + (drawn_offset - metrics.offset),
                    });
                    self.last = Some(LastArea { offset: metrics.offset, extent: metrics.extent, frame: cur_frame });
                    return;
                }
            }
        }

        self.tracked = pick_anchor(&anchors, area_rect);
        self.last = Some(LastArea { offset: metrics.offset, extent: metrics.extent, frame: cur_frame });
    }

    fn clear(&mut self) {
        self.tracked = None;
        self.last = None;
        self.awaiting_draw = None;
    }
}

/// Picks the best visible anchor in `area_rect`: highest [`AnchorKind`] first, then preferring an
/// anchor whose top starts inside the viewport (`y >= area_rect.y`), and among ties the topmost.
fn pick_anchor(anchors: &[(Response, AnchorKind)], area_rect: cpui::Rect) -> Option<Tracked> {
    let top = area_rect.y;
    let bottom = area_rect.y + area_rect.h;
    let mut best: Option<(AnchorKind, bool, f32, Id)> = None;
    for (resp, kind) in anchors {
        let r = resp.rect();
        if r.h <= 0.0 || r.y + r.h <= top || r.y >= bottom {
            continue;
        }
        let starts_inside = r.y >= top - 0.5;
        let rel_y = r.y - top;
        let better = match best {
            None => true,
            Some((best_kind, best_inside, best_y, _)) => {
                *kind > best_kind
                    || (*kind == best_kind && starts_inside && !best_inside)
                    || (*kind == best_kind && starts_inside == best_inside && rel_y < best_y)
            }
        };
        if better {
            best = Some((*kind, starts_inside, rel_y, resp.id()));
        }
    }
    best.map(|(_, _, rel_y, id)| Tracked { id, rel_y })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    struct Page {
        anchor: ScrollAnchor,
        banner_height: f32,
        scroll_offset: f32,
        card_y: f32,
    }

    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.anchor.begin();
            let (_, area) = ui.scroll().fill().children_with_response(|ui| {
                if self.banner_height > 0.0 {
                    ui.column().w_fill().h(self.banner_height).children(|_| {});
                }
                ui.column().w_fill().h(200.0).children(|_| {});
                let (_, card) = ui.key("card", |ui| {
                    ui.column().w_fill().h(100.0).children_with_response(|ui| {
                        ui.text("Card");
                    })
                });
                self.card_y = card.rect().y;
                self.anchor.add(&card, AnchorKind::Item);
                ui.column().w_fill().h(800.0).children(|_| {});
            });
            self.anchor.end_in(ui, &area, false);
            self.scroll_offset = ui.scroll_offset(&area);
        }
    }

    #[test]
    fn first_frame_reveal_is_not_undone_by_the_previous_layout() {
        struct Reveal(ScrollAnchor, bool, f32);
        impl App for Reveal {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.0.begin();
                let (_, area) = ui.scroll().fill().children_with_response(|ui| {
                    for i in 0..10 {
                        let (_, row) = ui.column().w_fill().h(100.).children_with_response(|_| {});
                        self.0.add(&row, AnchorKind::Section);
                        if i == 8 {
                            self.2 = row.rect().y;
                            if self.1 {
                                ui.scroll_into_view(&row);
                            }
                        }
                    }
                });
                self.0.end_in(ui, &area, std::mem::take(&mut self.1));
            }
        }
        let mut app = Reveal(ScrollAnchor::new(), true, 0.);
        let mut ctx = Context::new(cpui::Theme::dark());
        let mut target = Offscreen::new(400., 300., 1.).unwrap();
        for _ in 0..7 {
            let _ = ctx.frame(&mut target, &mut app);
        }
        assert!((0.0..=200.).contains(&app.2), "target y={}", app.2);
    }

    #[test]
    fn disappearing_or_growing_banner_above_keeps_card_pinned_on_screen() {
        let mut page = Page { anchor: ScrollAnchor::new(), banner_height: 80.0, scroll_offset: 0.0, card_y: 0.0 };
        let mut ctx = Context::new(cpui::Theme::dark());
        let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut page);
        }
        // Scroll down so the card sits inside the viewport while the banner is scrolled off.
        ctx.input.pointer = Some((200.0, 150.0));
        ctx.input.scroll = 180.0;
        let _ = ctx.frame(&mut target, &mut page);
        let _ = ctx.frame(&mut target, &mut page);
        let before_y = page.card_y;
        let before_offset = page.scroll_offset;
        assert!((before_offset - 180.0).abs() < 1.0, "offset={before_offset}");
        assert!((before_y - 100.0).abs() < 1.0, "card_y={before_y}");

        // Banner disappears (-80 px): card must remain at the exact same screen Y in a single frame.
        page.banner_height = 0.0;
        let _ = ctx.frame(&mut target, &mut page);
        let _ = ctx.frame(&mut target, &mut page);
        assert!((page.card_y - before_y).abs() < 1.0, "expected {before_y}, got {}", page.card_y);
        assert!((page.scroll_offset - (before_offset - 80.0)).abs() < 1.0, "offset={}", page.scroll_offset);

        // Banner reappears (+60 px): card stays pinned at the exact same screen Y.
        page.banner_height = 60.0;
        let _ = ctx.frame(&mut target, &mut page);
        let _ = ctx.frame(&mut target, &mut page);
        assert!((page.card_y - before_y).abs() < 1.0, "expected {before_y}, got {}", page.card_y);
        assert!((page.scroll_offset - (before_offset - 20.0)).abs() < 1.0, "offset={}", page.scroll_offset);
    }

    #[test]
    fn scroll_at_top_does_not_scroll_away_when_banner_appears() {
        let mut page = Page { anchor: ScrollAnchor::new(), banner_height: 0.0, scroll_offset: 0.0, card_y: 0.0 };
        let mut ctx = Context::new(cpui::Theme::dark());
        let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut page);
        }
        assert_eq!(page.scroll_offset, 0.0);
        page.banner_height = 60.0;
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut page);
        }
        assert_eq!(page.scroll_offset, 0.0, "top of page stays at 0 when a banner appears");
    }

    #[test]
    fn user_wheel_scroll_is_not_reverted_by_anchor() {
        let mut page = Page { anchor: ScrollAnchor::new(), banner_height: 80.0, scroll_offset: 0.0, card_y: 0.0 };
        let mut ctx = Context::new(cpui::Theme::dark());
        let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut page);
        }
        ctx.input.pointer = Some((200.0, 150.0));
        ctx.input.scroll = 150.0;
        let _ = ctx.frame(&mut target, &mut page);
        let _ = ctx.frame(&mut target, &mut page);
        assert!((page.scroll_offset - 150.0).abs() < 1.0, "offset={}", page.scroll_offset);

        ctx.input.scroll = 90.0;
        let _ = ctx.frame(&mut target, &mut page);
        let _ = ctx.frame(&mut target, &mut page);
        assert!((page.scroll_offset - 240.0).abs() < 1.0, "offset={}", page.scroll_offset);
    }

    #[test]
    fn shrinking_near_bottom_clamps_cleanly_without_losing_anchor() {
        struct BottomPage {
            anchor: ScrollAnchor,
            banner_height: f32,
            scroll_offset: f32,
            bottom_card_y: f32,
        }

        impl App for BottomPage {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                self.anchor.begin();
                let (_, area) = ui.scroll().fill().children_with_response(|ui| {
                    if self.banner_height > 0.0 {
                        ui.column().w_fill().h(self.banner_height).children(|_| {});
                    }
                    ui.column().w_fill().h(800.0).children(|_| {});
                    let (_, card) = ui.key("bottom-card", |ui| {
                        ui.column().w_fill().h(100.0).children_with_response(|ui| {
                            ui.text("Bottom Card");
                        })
                    });
                    self.bottom_card_y = card.rect().y;
                    self.anchor.add(&card, AnchorKind::Item);
                    ui.column().w_fill().h(200.0).children(|_| {});
                });
                self.anchor.end_in(ui, &area, false);
                self.scroll_offset = ui.scroll_offset(&area);
            }
        }

        let mut page = BottomPage { anchor: ScrollAnchor::new(), banner_height: 120.0, scroll_offset: 0.0, bottom_card_y: 0.0 };
        let mut ctx = Context::new(cpui::Theme::dark());
        let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
        for _ in 0..3 {
            let _ = ctx.frame(&mut target, &mut page);
        }
        // Total extent = 120 + 800 + 100 + 200 = 1220, max_offset = 920.
        // Scroll to 870 (50 px from bottom), then drop banner (-120 px -> new max_offset = 800).
        ctx.input.pointer = Some((200.0, 150.0));
        ctx.input.scroll = 870.0;
        let _ = ctx.frame(&mut target, &mut page);
        let _ = ctx.frame(&mut target, &mut page);
        let before_y = page.bottom_card_y;
        let before_offset = page.scroll_offset;
        assert!((before_offset - 870.0).abs() < 1.0, "offset={before_offset}");
        assert!((before_y - 50.0).abs() < 1.0, "card_y={before_y}");

        page.banner_height = 0.0;
        let _ = ctx.frame(&mut target, &mut page);
        let _ = ctx.frame(&mut target, &mut page);
        assert!((page.bottom_card_y - before_y).abs() < 1.0, "expected {before_y}, got {}", page.bottom_card_y);
        assert!((page.scroll_offset - (before_offset - 120.0)).abs() < 1.0, "offset={}", page.scroll_offset);
    }
}
