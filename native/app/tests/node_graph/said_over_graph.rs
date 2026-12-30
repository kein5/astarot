//! What the graph says about itself, over a real core: the line of a stop right under the tools, and
//! the guide of a step under way at the foot of the canvas (decided on 2026-12-24).
use super::*;
use astarot_core::config::keys;
use cpui::accesskit::Rect as Bounds;

struct Desk {
    run: TestRealtime,
    app: SettingsApp,
    ctx: Context,
    target: Offscreen,
}

impl Desk {
    fn new(width: f32, height: f32) -> Self {
        let run = TestRealtime::start();
        let app = run.build_app();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut desk = Self { run, app, ctx, target: offscreen_with_jp_fonts(width, height, 1.) };
        desk.frames(6);
        desk
    }

    fn frames(&mut self, count: u32) {
        step_frames(&mut self.ctx, &mut self.target, &mut self.app, count);
    }

    /// Where the words or the button `label` stand.
    fn find(&self, label: &str) -> Option<Bounds> {
        self.ctx.accessibility().nodes.iter().find(|(_, n)| [n.label(), n.value()].contains(&Some(label))).and_then(|(_, n)| n.bounds())
    }

    fn press(&mut self, at: Bounds) {
        let (x, y) = middle(at);
        click_at(&mut self.ctx, &mut self.target, &mut self.app, x, y);
    }

    /// Where the microphone's output is drawn, and the top of the canvas.
    fn places(&self) -> ((f32, f32), f32) {
        let project = self.run.realtime.backend().core().default_project();
        (port_screen_pos(&self.app, &project, "in.mic", PortDirection::Out, "audio"), self.app.node_graph().canvas.viewport.y)
    }
}

#[test]
fn a_stop_is_one_line_under_the_tools_and_moves_no_card() {
    let _language = astarot_i18n::testing::use_language("ja");
    for (width, height) in [(1280., 720.), (870., 654.)] {
        let mut desk = Desk::new(width, height);
        let config = desk.run.realtime.config();
        config.write(keys::ENABLE_TRANSLATION, true).unwrap();
        desk.frames(6);
        let (card, top) = desk.places();

        stop_all(&mut desk.ctx, &mut desk.target, &mut desk.app);
        wait_for_graph(&mut desk.ctx, &mut desk.target, &mut desk.app, ng::RESTORE_PREVIOUS);
        desk.frames(2);
        let (now, lower) = desk.places();
        assert!((now.0 - card.0).abs() < 0.5 && (now.1 - card.1).abs() < 0.5, "{card:?} -> {now:?}");
        let title = desk.find(&ng::ALL_STOPPED.to_string()).expect("the words of the stop");
        let back = desk.find(&ng::RESTORE_PREVIOUS.to_string()).expect("the way back");
        for part in [title, back] {
            assert!(part.y0 as f32 >= top && part.y1 as f32 <= lower, "{part:?} between {top} and {lower}");
        }
        assert!(lower - top <= 32.5, "one line: {top} -> {lower}");
        assert!(back.x0 > title.x1 && width - back.x1 as f32 <= 40., "at the right end: {back:?}");
        save_offscreen_png(&desk.target, &format!("stopped-{width}.png"));

        // What was stopped is no longer the same: the line leads to the switches instead.
        config.write(keys::SEND_MESSAGE_TO_VRC, !config.read(keys::SEND_MESSAGE_TO_VRC)).unwrap();
        wait_for_graph(&mut desk.ctx, &mut desk.target, &mut desk.app, ng::RESTORE_CHANGED);
        assert!(desk.find(&ng::RESTORE_PREVIOUS.to_string()).is_none());
        assert!(desk.find(&astarot_i18n::keys::cpui::first_run::OPEN_CONTROL_PANEL.to_string()).is_some());
        assert_eq!(desk.places(), (now, lower));

        // With something on again there is nothing left to say, and the canvas has its room back.
        config.write(keys::ENABLE_TRANSLATION, true).unwrap();
        desk.frames(6);
        assert!(desk.find(&ng::ALL_STOPPED.to_string()).is_none());
        let (after, back_up) = desk.places();
        assert!((after.1 - card.1).abs() < 0.5 && (back_up - top).abs() < 0.5, "{card:?} -> {after:?}");
        desk.run.shutdown();
    }
}

#[test]
fn a_step_under_way_is_told_at_the_foot_of_the_canvas() {
    let _language = astarot_i18n::testing::use_language("ja");
    // The last window is so low that the guide has a row of its own.
    for (width, height) in [(1280., 720.), (870., 654.), (870., 300.)] {
        let mut desk = Desk::new(width, height);
        let before = desk.places();
        let nodes = desk.app.node_graph().canvas.viewport;
        let placing = tr!(ng::stage2::PLACEMENT_BANNER, kind = astarot_ui::node_graph::catalog::display_kind_name("core.glossary")).to_string();

        desk.app.node_graph_mut().canvas.placing_kind = Some("core.glossary".into());
        desk.frames(3);
        assert_eq!(desk.places(), before, "nothing stands over the canvas");
        let words = desk.find(&placing).expect("what is being placed");
        let canvas = desk.app.node_graph().canvas.viewport;
        let instruction = desk.find(&ng::stage2::PLACEMENT_CLICK.to_string()).expect("both click and Enter are explained");
        let cancel = desk.find(&ng::stage2::STEP_CANCEL.to_string()).expect("cancel placement");
        assert!(instruction.x0 >= canvas.x as f64 && instruction.x1 <= (canvas.x + canvas.w) as f64);
        assert!(words.y0 < cancel.y1 && cancel.y0 < words.y1, "the status and cancel stay together at {width}×{height}");
        let foot = canvas.y + canvas.h;
        assert!((foot - words.y1 as f32).abs() < 40., "{words:?} at {foot}");
        if height > 400. {
            let centre = (words.x0 as f32 + cancel.x1 as f32) / 2.;
            assert!((centre - (canvas.x + canvas.w / 2.)).abs() < 12., "in the middle: {centre} of {canvas:?}");
            assert_eq!(canvas, nodes);
        }
        save_offscreen_png(&desk.target, &format!("placing-{height}.png"));

        // The words are not a place on the canvas. The button beside the key ends the step.
        desk.press(words);
        assert!(desk.app.node_graph().canvas.placing_kind.is_some(), "a press on the words places nothing");
        let cancel = desk.find(&ng::stage2::STEP_CANCEL.to_string()).unwrap();
        desk.press(cancel);
        assert!(desk.app.node_graph().canvas.placing_kind.is_none());
        assert!(desk.find(&placing).is_none());
        assert!(!desk.app.node_graph().has_unsaved_changes(), "nothing was placed");

        // Connecting with the keyboard is told in the same place.
        let project = desk.run.realtime.backend().core().default_project();
        assert!(desk.app.node_graph_mut().canvas.start_keyboard_wire("in.mic", &project));
        desk.frames(3);
        let arrow = |desk: &Desk| desk.ctx.accessibility().nodes.iter().find(|(_, n)| n.role() == Role::Status && n.label().is_some_and(|l| l.contains(" → "))).and_then(|(_, n)| n.bounds());
        let said = arrow(&desk).expect("the two ends");
        let foot = { let canvas = desk.app.node_graph().canvas.viewport; canvas.y + canvas.h };
        assert!((foot - said.y1 as f32).abs() < 70., "{said:?} at {foot}");
        save_offscreen_png(&desk.target, &format!("wire-{height}.png"));
        let cancel = desk.find(&ng::stage2::STEP_CANCEL.to_string()).unwrap();
        desk.press(cancel);
        assert!(desk.app.node_graph().canvas.keyboard_wire.is_none() && arrow(&desk).is_none());
        desk.run.shutdown();
    }
}

/// With the details of a node open below, the view commands lie across the foot of the canvas.
#[test]
fn the_guide_keeps_its_words_whole_beside_the_view_commands() {
    let _language = astarot_i18n::testing::use_language("ja");
    for width in [870., 640.] {
        let mut desk = Desk::new(width, 654.);
        let project = desk.run.realtime.backend().core().default_project();
        desk.app.node_graph_mut().drawer = DetailDrawer::Node("in.mic".into());
        assert!(desk.app.node_graph_mut().canvas.start_keyboard_wire("in.mic", &project));
        desk.frames(3);
        save_offscreen_png(&desk.target, &format!("wire-beside-tools-{width}.png"));
        let tools = desk.app.node_graph().metrics.tools_rect.expect("the view commands");
        let canvas = desk.app.node_graph().canvas.viewport;
        for word in [ng::stage2::KEYBOARD_WIRE_CONNECT, ng::stage2::STEP_CANCEL] {
            let place = desk.find(&word.to_string()).unwrap_or_else(|| panic!("{word}"));
            assert!(place.y1 - place.y0 < 34., "one line at {width}: {word} {place:?}");
            assert!(place.x0 as f32 > tools.x + tools.w && place.x1 as f32 <= canvas.x + canvas.w, "{word} {place:?} beside {tools:?}");
        }
        desk.run.shutdown();
    }
}
