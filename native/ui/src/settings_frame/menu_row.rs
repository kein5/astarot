//! A row of the settings menu: an icon, a name and the current value on one line.

use crate::role_icon::RoleIcon;
use cpui::{Align, Font, FontWeight, Painter, Rect, Response, Side, Sizing, Theme, Ui};
use cpui::accesskit::Role;
use segal_cpui::{SegalTheme, SegalTypography, middle_ellipsis, sentence_prefix};

/// Heights of page and action rows and their contents, in logical px at 100%.
const ROW: f32 = 36.0;
const SHORT_ROW: f32 = 40.0;
const ICON: f32 = 17.0;
/// Align the icon with the group heading and keep matching padding on the value side.
pub(super) const ROW_PADDING: f32 = 8.0;
const ICON_GAP: f32 = 6.0;
const VALUE_PADDING: f32 = ROW_PADDING;
/// The mark that something on a page waits for the user, and the room before it.
const DOT: f32 = 7.0;
const DOT_GAP: f32 = 6.0;
/// How high a line of text is, as a part of its size.
const LINE: f32 = 1.35;

pub(super) struct MenuRow<'a> {
    pub icon: RoleIcon,
    pub name: &'a str,
    /// The name for assistive technology, and in the tooltip where the row does not show it all.
    pub full: &'a str,
    /// The current value beside the name.
    pub value: Option<&'a str>,
    pub attention: bool,
    /// What a press does, for a row that opens no page. Assistive technology reads that row as a
    /// button, and it stays quiet.
    pub action: Option<&'a str>,
}

/// How much larger than at 100% the words are. They get no smaller than the smallest UI size
/// draws them, and neither do the rows around them.
pub(super) fn words_scale(theme: &SegalTheme) -> f32 {
    theme.typography.body / SegalTypography::default_scale().body
}

/// Draws `row`. A press, or Space or Enter while it has the keyboard, sets `current` to `value`.
pub(super) fn menu_row<V: PartialEq>(ui: &mut Ui<'_>, theme: &SegalTheme, current: &mut V, value: V, row: MenuRow<'_>) -> Response {
    let p = theme.palette;
    let factor = words_scale(theme);
    let height = (if row.value.is_some() { ROW } else { SHORT_ROW } * factor).round();
    let radius = theme.radii.control;
    let open = *current == value;
    let quiet = row.action.is_some() && row.value.is_none();
    // The item takes the press and the keyboard, and draws the ground and the ring: CPUI shows the
    // ground of the row that is open at half strength under the pointer.
    let ground = Theme { muted: p.selected, radius_sm: radius, row_height: height, ..ui.theme() };
    let mut cut = false;
    let response = ui.stack().w_fill().h(height).children(|ui| {
        let response = ui.with_theme(ground, |ui| {
            let item = ui.sidebar_item(current, value, "").aria_label(row.full);
            match (row.action, row.value) {
                (Some(_), _) => item.aria_role(Role::Button).response(),
                (None, Some(value)) => item.aria_description(value).response(),
                (None, None) => item.response(),
            }
        });
        ui.canvas(Sizing::FILL, height).pointer_events_none().paint(|painter| cut = face(painter, theme, &row, factor, open, quiet));
        response
    });
    if let Some(action) = row.action {
        segal_cpui::tooltip(ui, theme, &response, action).side(Side::Right).align(Align::Center);
    } else if cut || row.full != row.name {
        let words = row.value.map_or_else(|| row.full.to_owned(), |value| format!("{}\n{value}", row.full));
        segal_cpui::tooltip(ui, theme, &response, &words).side(Side::Right).align(Align::Center);
    }
    response
}

/// Paints what the row shows, and says whether some of its words did not fit.
fn face(painter: &mut Painter<'_>, theme: &SegalTheme, row: &MenuRow<'_>, factor: f32, open: bool, quiet: bool) -> bool {
    let p = theme.palette;
    let (width, height) = painter.size();
    let icon = (ICON * factor).round();
    row.icon.paint(painter, Rect::new(ROW_PADDING, ((height - icon) * 0.5).round(), icon, icon), if open { p.text } else { p.secondary_text });
    let x = ROW_PADDING + icon + (ICON_GAP * factor).round();
    let room = (width - x - VALUE_PADDING).max(0.0);

    let name_font = Font::ui(theme.typography.body).weight(FontWeight::MEDIUM);
    let value_font = Font::ui(12. * factor);
    let name_line = theme.typography.body * LINE;
    let top = ((height - name_line) * 0.5).round();

    // The mark stands after the name, so that no word moves when it comes or goes.
    let (dot, gap) = ((DOT * factor).round(), (DOT_GAP * factor).round());
    let name_room = if row.attention { (room - gap - dot).max(0.0) } else { room };
    let name = middle_ellipsis(row.name, name_room, |words| painter.measure(name_font, words));
    painter.text(name_font, (x, top), &name, if quiet { p.secondary_text } else { p.text });
    let mut cut = name != row.name;
    if row.attention {
        let at = x + painter.measure(name_font, &name).ceil() + gap;
        painter.rounded(Rect::new(at, (top + (name_line - dot) * 0.5).round(), dot, dot), dot * 0.5, p.state_warning);
    }
    if let Some(value) = row.value {
        let left = name_room - painter.measure(name_font, &name) - (4. * factor).round();
        let shown = if left >= 28. * factor || painter.measure(value_font, value) <= left {
            sentence_prefix(value, left, |words| painter.measure(value_font, words))
        } else { String::new() };
        let start = width - VALUE_PADDING - painter.measure(value_font, &shown);
        painter.text(value_font, (start, (height - 12. * factor * LINE) * 0.5), &shown, p.secondary_text);
        cut |= shown != value;
    }
    cut
}
