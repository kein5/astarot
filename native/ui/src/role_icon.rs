//! The icon of a role, away from the graph.
//!
//! A settings page and a line of the log that stand for what a node does have the icon of that
//! node. What no node does has an icon of CPUI's set.

use crate::node_graph::card_frame::{CardIconGlyph, draw_kind_icon_zoomed};
use crate::node_graph::catalog::kind_glyph;
use cpui::{Color, IconName, Painter, Rect};

/// The side a node's icon is drawn at to look as large as one of CPUI's set, which leaves more
/// room at its edges. At its own size it is 18 wide.
const DRAWN_AS: f32 = 20.;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum RoleIcon {
    Node(CardIconGlyph),
    Named(IconName),
}

impl RoleIcon {
    /// The icon of the nodes of `kind`.
    pub fn of(kind: &str) -> Self {
        Self::Node(kind_glyph(kind))
    }

    pub fn paint(self, p: &mut Painter<'_>, at: Rect, color: Color) {
        match self {
            Self::Node(glyph) => draw_kind_icon_zoomed(p, glyph, (at.x + at.w / 2., at.y + at.h / 2.), at.w / DRAWN_AS, color),
            Self::Named(name) => p.icon(name, at, color),
        }
    }
}

impl From<IconName> for RoleIcon {
    fn from(name: IconName) -> Self {
        Self::Named(name)
    }
}
