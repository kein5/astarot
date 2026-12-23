//! The setup card of the open sidebar: an icon, a bar, a count and an arrow, which unfold what to
//! do next.
use super::*;
use astarot_core::config::keys;
use astarot_ui::setup_progress::ReadinessSource;
use cpui::accesskit::{Node, Rect, Toggled};

/// The arrow of the card, the only button that is named after how far the setup is.
fn node(ctx: &Context) -> Option<Node> {
    let name = tr!(astarot_i18n::keys::cpui::first_run::PROGRESS, done = "", total = "").to_string();
    let name = name.trim_end_matches('/');
    ctx.accessibility().nodes.iter().map(|(_, n)| n).find(|n| n.role() == Role::Button && n.label().is_some_and(|label| label.starts_with(name))).cloned()
}

/// Where the arrow stands, and whether the card is open. None without a card in the open sidebar.
pub(super) fn arrow(ctx: &Context) -> Option<(Rect, bool)> {
    node(ctx).map(|n| (n.bounds().unwrap(), n.toggled() == Some(Toggled::True)))
}

pub(super) fn name(ctx: &Context) -> String {
    node(ctx).expect("the setup card").label().unwrap().to_owned()
}

/// Opens the card if there is one and it is folded.
pub(super) fn unfold(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp) {
    if let Some((at, false)) = arrow(ctx) {
        press(ctx, target, app, at);
        assert_eq!(arrow(ctx).map(|arrow| arrow.1), Some(true));
    }
}

fn press(ctx: &mut Context, target: &mut Offscreen, app: &mut SettingsApp, at: Rect) {
    click_at(ctx, target, app, ((at.x0 + at.x1) / 2.) as f32, ((at.y0 + at.y1) / 2.) as f32);
    step_frames(ctx, target, app, 3);
}

fn button(ctx: &Context, key: astarot_i18n::Key) -> Option<Rect> {
    let name = key.to_string();
    ctx.accessibility().nodes.iter().find_map(|(_, n)| (n.role() == Role::Button && n.label() == Some(&name)).then(|| n.bounds()).flatten())
}

fn meter(ctx: &Context) -> Rect {
    ctx.accessibility().nodes.iter().find_map(|(_, n)| (n.role() == Role::ProgressIndicator).then(|| n.bounds()).flatten()).expect("the bar")
}

/// The middle of what is drawn left of `x` and as high as `row`, on the ground at its left end.
fn icon_center(target: &Offscreen, row: Rect, x: f64) -> f32 {
    let snap = target.snapshot();
    let (top, bottom) = (row.y0.ceil() as usize + 4, row.y1 as usize - 4);
    let differs = |x: usize, y: usize| {
        let (a, b) = (snap.pixels[y * snap.width as usize + x], snap.pixels[y * snap.width as usize + 26]);
        [16, 8, 0].iter().any(|shift| ((a >> shift) & 0xff).abs_diff((b >> shift) & 0xff) > 12)
    };
    let inked: Vec<_> = (26..x as usize).filter(|&x| (top..bottom).any(|y| differs(x, y))).collect();
    let (first, last) = (inked.first().expect("an icon"), inked.last().unwrap());
    (first + last + 1) as f32 / 2.
}

/// The app with `workflows` of the user's, a missing speech model and the first-run dialog closed.
fn stage(run: &TestRealtime, workflows: usize, scale: i64, height: f32) -> (SettingsApp, Context, Offscreen) {
    let core = run.realtime.backend().core();
    core.config().set("UI_SCALING", json!(scale)).unwrap();
    core.config().set("WORKFLOW_SIDEBAR_WIDTH", json!(274)).unwrap();
    for i in 1..=workflows {
        core.save_project(core.default_project().duplicate(format!("配信用の字幕 {i}"))).unwrap();
    }
    let mut app = run.build_app();
    let mut ctx = Context::new(app.theme().to_cpui_theme());
    ctx.set_window_focused(true);
    let mut target = offscreen_with_jp_fonts(1280., height, 1.);
    step_frames(&mut ctx, &mut target, &mut app, 8);
    if app.first_run_mut().is_open() {
        ctx.input.push_key(Key::Escape);
        step_frames(&mut ctx, &mut target, &mut app, 4);
    }
    readiness(&mut app, false);
    step_frames(&mut ctx, &mut target, &mut app, 4);
    (app, ctx, target)
}

fn readiness(app: &mut SettingsApp, ready: bool) {
    let mic = if ready { json!({"ready": true}) } else { json!({"ready": false, "reason": "asr_models"}) };
    let others = json!({"ready": true});
    let all = json!({"transcription_send": mic, "transcription_receive": others, "translation": others});
    app.setup_monitor_mut().set_for_test(ReadinessSource::Loaded(all), None);
}

const INSIDE: [astarot_i18n::Key; 3] = [ng::SETUP_ASR_MODELS, ng::sidebar::CHECKLIST, ng::sidebar::CLOSE_SETUP];

#[test]
fn the_card_starts_as_an_icon_a_bar_a_count_and_an_arrow_and_unfolds_what_to_do_next() {
    let _lang = astarot_i18n::testing::use_language("ja");
    for (workflows, scale) in [(1, 100), (0, 100), (1, 150), (1, 200)] {
        let run = TestRealtime::isolated(false, |_| {});
        let (mut app, mut ctx, mut target) = stage(&run, workflows, scale, 720.);
        save_offscreen_png(&target, &format!("setup-folded-{workflows}-{scale}.png"));
        let at = format!("{workflows} workflows, {scale}%");
        let (folded, open) = arrow(&ctx).unwrap();
        assert!(!open && INSIDE.iter().all(|&key| button(&ctx, key).is_none()), "{at}");
        // What the bar is of stands in the hint alone.
        let word = ng::SETUP_SHORT.to_string();
        assert!(!ctx.accessibility().nodes.iter().any(|(_, n)| n.value() == Some(&word) || n.label() == Some(&word)), "{at}");
        let bar = meter(&ctx);
        let (list, log) = (button(&ctx, ng::stage2::NEW_WORKFLOW).unwrap(), button(&ctx, ng::sidebar::LOG).unwrap());
        assert!((folded.x0 - list.x0).abs() < 1. && bar.x1 <= folded.x0 && folded.y1 <= log.y0, "{at}: {bar:?} {folded:?} {list:?}");

        // The icon stands over those of the screens, which are as far from their names.
        let icons = [bar, log].map(|row| icon_center(&target, row, bar.x0 - 2.));
        assert!((icons[0] - icons[1]).abs() <= 1., "{at}: {icons:?}");

        // The bar takes the press as the arrow does.
        press(&mut ctx, &mut target, &mut app, bar);
        save_offscreen_png(&target, &format!("setup-open-{workflows}-{scale}.png"));
        let (head, open) = arrow(&ctx).unwrap();
        assert!(open, "{at}");
        let [next, checklist, close] = INSIDE.map(|key| button(&ctx, key).unwrap_or_else(|| panic!("{at}: no {key}")));
        assert!(close.x1 <= head.x0 && (close.y0 - head.y0).abs() < 1. && meter(&ctx).x1 <= close.x0, "{at}: {close:?} {head:?}");
        assert!(head.y1 <= next.y0 && next.y1 <= checklist.y0 && checklist.y1 <= log.y0, "{at}: {head:?} {next:?} {checklist:?} {log:?}");
        // The screens' buttons keep their places.
        assert_eq!(button(&ctx, ng::sidebar::LOG), Some(log), "{at}");

        // The arrow keeps the keyboard and folds the card again.
        assert_eq!(focused_label(&ctx), name(&ctx), "{at}");
        for open in [false, true, false] {
            ctx.input.push_key(Key::Enter);
            step_frames(&mut ctx, &mut target, &mut app, 3);
            assert_eq!(arrow(&ctx).unwrap().1, open, "{at}");
            assert_eq!(focused_label(&ctx), name(&ctx), "{at}");
        }
        assert_eq!(arrow(&ctx).unwrap().0, folded, "{at}");
        run.shutdown();
    }
}

#[test]
fn two_presses_at_one_place_never_put_the_card_away() {
    let _lang = astarot_i18n::testing::use_language("ja");
    // With nothing left to prepare the open card has one line less.
    for ready in [false, true] {
        let run = TestRealtime::isolated(false, |_| {});
        let (mut app, mut ctx, mut target) = stage(&run, 1, 100, 720.);
        readiness(&mut app, ready);
        step_frames(&mut ctx, &mut target, &mut app, 4);
        let (at, _) = arrow(&ctx).unwrap();
        press(&mut ctx, &mut target, &mut app, at);
        assert_eq!(button(&ctx, ng::SETUP_ASR_MODELS).is_none(), ready);
        press(&mut ctx, &mut target, &mut app, at);
        assert!(arrow(&ctx).is_some_and(|arrow| arrow.1), "ready {ready}");
        assert!(!run.realtime.config().read(keys::WORKFLOW_CARD_DISMISSED), "ready {ready}");
        run.shutdown();
    }
}

#[test]
fn whole_rows_stay_above_the_card_at_double_scale() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::isolated(false, |_| {});
    let (mut app, mut ctx, mut target) = stage(&run, 6, 200, 720.);
    for (open, expected) in [(false, 4), (true, 3)] {
        if open {
            unfold(&mut ctx, &mut target, &mut app);
        }
        save_offscreen_png(&target, &format!("setup-rows-at-double-scale-{open}.png"));
        let (head, _) = arrow(&ctx).unwrap();
        let rows: Vec<_> = ctx.accessibility().nodes.iter().filter_map(|(_, n)|
            (n.role() == Role::Button && n.label()?.contains(" / 7  ")).then(|| n.bounds()).flatten()
        ).collect();
        let whole = rows.iter().filter(|row| row.y0 >= 0. && row.y1 <= head.y0).count();
        assert_eq!(whole, expected, "open {open}: {rows:?} {head:?}");
    }
    run.shutdown();
}
