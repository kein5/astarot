//! Tests of the ground the graph stands on and of the line around it.

use astarot_core::controller::messages::plan::free_graph::PortKind;
use super::{catalog::port_kind_color, graph_border};
use segal_cpui::{SegalTheme, contrast_ratio, themes::ALL_PRESETS, tint_over};
use astarot_i18n::keys::node_graph::{self as ng, sidebar as words};
use cpui::accesskit::Role;
use cpui::{Color, Rect};

use super::catalog::AddDialogMode;
use super::graph_ground;
use super::rail::tests::Shown;

fn near(shown: [u8; 3], color: Color) -> bool {
    let wanted = [color.r, color.g, color.b].map(|part| (part * 255.).round() as u8);
    shown.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 1)
}

fn themed(theme: SegalTheme, size: (f32, f32)) -> Shown {
    let mut shown = Shown::new(size, 100);
    shown.0.theme = theme.with_reduced_motion(true);
    shown.1.set_theme(shown.0.theme.to_cpui_theme());
    shown.frames(3);
    shown
}

/// A point low in the graph with no dot, wire or card over its ground. No dialog reaches it.
fn bare(shown: &Shown, graph: Rect) -> (f32, f32) {
    let ground = graph_ground(&shown.0.theme);
    let y = (graph.y + graph.h - 24.).floor();
    let x = (0..graph.w as u32).map(|x| graph.x + x as f32 + 2.).find(|&x| near(shown.pixel(x, y), ground));
    (x.expect("the ground"), y)
}

#[test]
fn the_graph_stands_on_a_contrasting_ground_with_a_line_around_it() {
    let _language = astarot_i18n::testing::use_language("en");
    for preset in ALL_PRESETS {
        // The canvas, and the list a narrow window has in its place.
        for size in [(1280., 720.), (560., 720.)] {
            let at = format!("{} {size:?}", preset.id);
            let theme = SegalTheme::from_colors(preset.colors);
            let (palette, ground) = (theme.palette, graph_ground(&theme));
            let mut shown = themed(theme, size);
            let graph = shown.0.view.canvas.viewport;
            let (left, right, bottom) = (graph.x.round(), (graph.x + graph.w).round(), (graph.y + graph.h).round());
            let (x, y) = bare(&shown, graph);

            assert!(near(shown.pixel(left - 1., y), graph_border(&theme)), "{at}: {:x?} at the left", shown.pixel(left - 1., y));
            assert!(near(shown.pixel(left - 2., y), palette.rail), "{at}: {:x?} outside", shown.pixel(left - 2., y));
            assert!(near(shown.pixel(right, y), graph_border(&theme)), "{at}: {:x?} at the right", shown.pixel(right, y));
            let middle = ((left + right) / 2.).floor();
            assert!(near(shown.pixel(middle, 0.), graph_border(&theme)), "{at}: {:x?} at the top", shown.pixel(middle, 0.));
            assert!(near(shown.pixel(middle, bottom), graph_border(&theme)), "{at}: {:x?} at the bottom", shown.pixel(middle, bottom));
            // The tools over the graph stand on the same ground.
            assert!(near(shown.pixel(left + 1., 20.), ground), "{at}: {:x?} beside the tools", shown.pixel(left + 1., 20.));

            // The tools are as far from the pane's edges as if there were no line, so they keep their room.
            let inset = if size.0 < 620. { theme.spacing.small } else { super::pane_inset(&theme) };
            let top = shown.place(ng::stage2::ADD_NODE).y;
            let nodes = shown.1.accessibility().nodes;
            let buttons = nodes.iter().filter(|(_, n)| n.role() == Role::Button).filter_map(|(_, n)| n.bounds());
            let last = buttons.filter(|r| r.y0 as f32 <= top).map(|r| r.x1 as f32);
            // The width of the tools leaves out the room the host has at both sides of the window.
            let end = size.0 - 2. * super::EDGE - last.fold(0., f32::max);
            assert!((top - inset).abs() < 0.6 && (end - inset).abs() < 0.6, "{at}: {top} from the top and {end} from the end, not {inset}");

            // A dialog's cover never makes what is under it lighter.
            let before = shown.pixel(x, y);
            shown.0.view.add_dialog.open(AddDialogMode::Palette);
            shown.frames(3);
            let covered = shown.pixel(x, y);
            assert!(covered.iter().zip(before).all(|(now, then)| *now <= then), "{at}: {before:x?} became {covered:x?}");
        }
    }
}

#[test]
fn the_other_screens_keep_their_ground_and_have_no_line() {
    let _language = astarot_i18n::testing::use_language("en");
    let mut shown = themed(SegalTheme::default(), (1280., 720.));
    let canvas = shown.0.theme.palette.canvas;
    let left = shown.0.view.canvas.viewport.x.round();
    for page in [words::LOG, words::RESOURCES] {
        if page == words::RESOURCES {
            shown.0.view.sidebar.show_resources();
            shown.frames(3);
        } else {
            shown.click(page);
        }
        for x in [left - 1., left, left + 3.] {
            assert!(near(shown.pixel(x, 300.), canvas), "{page}: {:x?} at {x}", shown.pixel(x, 300.));
        }
    }
}

#[test]
fn what_is_drawn_on_the_graphs_ground_can_be_read() {
    for preset in ALL_PRESETS {
        let theme = SegalTheme::from_colors(preset.colors);
        let (p, ground) = (theme.palette, graph_ground(&theme));
        let check = |what: &str, ink: Color, on: Color, least: f32| {
            let ratio = contrast_ratio(ink, on);
            assert!(ratio >= least, "{}: {what} {ratio:.2}, short of {least}", preset.id);
        };
        for (what, ink) in [("text", p.text), ("secondary text", p.secondary_text), ("descriptions", p.description_text),
            ("active", p.state_active), ("warning", p.state_warning), ("failed", p.state_failed)] {
            check(what, ink, ground, 4.5);
        }
        for (what, ink) in [("audio wires", port_kind_color(PortKind::Audio, &theme)), ("text wires", port_kind_color(PortKind::Text, &theme)), ("event wires", port_kind_color(PortKind::Event, &theme)), ("image wires", port_kind_color(PortKind::Image, &theme)),
            ("a field's edge", p.field_border), ("the focus ring", tint_over(theme.to_cpui_theme().ring, ground))] {
            check(what, ink, ground, 3.);
        }
        // The line is seen from both sides, and the graph gives text more contrast than the surrounding rail.
        assert!(contrast_ratio(p.text, ground) > contrast_ratio(p.text, p.rail), "{}: the graph lacks contrast", preset.id);
        check("the line on the graph", graph_border(&theme), ground, 1.5);
        check("the line on the rail", graph_border(&theme), p.rail, 1.3);
        check("the ground beside the rail", p.rail, ground, 1.05);
    }
}
