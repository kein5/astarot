//! F6 and Shift+F6: from one area of the main window to the next, past the controls between them.
//!
//! The areas stand in the order of the window: the sidebar, the settings' list of pages while the
//! settings are open, and what the screen shows. CPUI does not say in which container the keyboard
//! is, so the sidebar and the list of pages tell whether one of their controls has it. Anywhere
//! else, the bottom bar and no control at all included, counts as the last area.

use cpui::{Action, Keymap, Response, Ui};

cpui::actions! {
    /// The ways between the areas. CPUI reports none of them while a dialog is open.
    pub(crate) enum AreaAction {
        Next = "astarot.next-area",
        Previous = "astarot.previous-area",
    }
}

/// The keys of the main window.
pub(crate) fn keymap() -> Keymap {
    Keymap::new().bind("f6", AreaAction::Next).bind("shift-f6", AreaAction::Previous)
}

/// The way asked for in this frame.
pub(crate) fn asked(ui: &Ui<'_>) -> Option<AreaAction> {
    // The input method has the keys while it composes.
    let composes = !ui.input().preedit.is_empty();
    (!composes).then(|| AreaAction::all().iter().copied().find(|&way| ui.action(way)))?
}

/// An area as it was drawn in this frame.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Area {
    /// Whether one of its controls has the keyboard.
    pub keys: bool,
    /// The control that takes the keyboard when it comes in. An area without one is passed over.
    pub entry: Option<Response>,
}

/// The control the keyboard goes to from the area it is in, or from the last one.
pub(crate) fn entry(areas: &[Area], way: AreaAction) -> Option<Response> {
    let count = areas.len();
    let from = areas.iter().position(|area| area.keys).unwrap_or(count.checked_sub(1)?);
    (1..count)
        .map(|step| match way {
            AreaAction::Next => (from + step) % count,
            AreaAction::Previous => (from + count - step) % count,
        })
        .find_map(|at| areas[at].entry)
}
