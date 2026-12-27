//! The rows of the workflow list in the whole window: a row shows its state with the mark before
//! the name and the icons under it, and the words stay in what a reader hears and in the tooltip.

use super::*;
use cpui::accesskit::Rect;
use segal_cpui::{ItemMark, node_card::PORT_AUDIO_COLOR};

const NAME: &str = "字幕だけ";
const NODES: [&str; 4] = ["tpl.mic", "tpl.asr", "tpl.tx", "tpl.caption"];

/// One row as it stands in the window.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    /// What a reader hears, and the words of the tooltip, which a reader has as the description.
    said: String,
    hint: String,
    place: Rect,
    mark: ItemMark,
    /// The pixels of the mark, from the left edge of the row to the gap before the name.
    ink: Vec<(u32, u32, u32)>,
    /// The colors of what is drawn under the name.
    line: std::collections::BTreeSet<u32>,
}

/// The default workflow and one other, which is open and applied.
struct Stage {
    host: LargeGraphHost,
    ctx: Context,
    target: Offscreen,
    now: Instant,
    scale: f32,
}

impl Row {
    /// Whether an icon under the name has this color.
    fn lit(&self, color: cpui::Color) -> bool {
        self.line.iter().any(|drawn| [(16, color.r), (8, color.g), (0, color.b)].iter()
            .all(|(shift, v)| (((drawn >> shift) & 0xff) as f32 - v * 255.).abs() < 40.))
    }

    /// Where the row, and the mark in it, stand: the first and the last column and line of its pixels.
    fn stand(&self) -> (Rect, [u32; 4]) {
        let (x, y) = (|| self.ink.iter().map(|p| p.0), || self.ink.iter().map(|p| p.1));
        (self.place, [x().min().unwrap(), x().max().unwrap(), y().min().unwrap(), y().max().unwrap()])
    }
}

impl Stage {
    fn new(run: &TestRealtime, template: WorkflowTemplate, scale: i64, still: bool) -> Self {
        let mut host = sidebar_host(run);
        host.theme = SegalTheme::lilac().with_ui_scaling(scale).with_reduced_motion(still);
        host.audience = LiveAudienceSummary::default();
        host.projects.saved.truncate(1);
        let project = &mut host.projects.saved[0];
        project.name = NAME.into();
        project.graph = template.build_graph("1");
        host.projects.active = Some(project.clone());
        host.view.restore_view_state(GraphViewState { last_plan_id: 1, ..Default::default() }, &host.projects);
        let mut ctx = Context::new(host.theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(host.width, host.height, 1.);
        open_sidebar(&mut ctx, &mut target, &mut host);
        Self { host, ctx, target, now: Instant::now(), scale: scale as f32 / 100. }
    }

    fn turn_on(&mut self, nodes: &[&str]) {
        for project in [&mut self.host.projects.saved[0], self.host.projects.active.as_mut().unwrap()] {
            for id in NODES {
                if project.graph.nodes.iter().any(|node| node.id == id) {
                    project.graph.set_node_enabled(id, nodes.contains(&id)).unwrap();
                }
            }
        }
    }

    fn frames(&mut self, count: usize, step: u64) {
        for _ in 0..count {
            self.now += Duration::from_millis(step);
            self.ctx.input.time = Some(self.now);
            let _ = self.ctx.frame(&mut self.target, &mut self.host);
        }
    }

    /// The row at `position` in the list.
    fn row(&self, position: &str) -> Row {
        let (said, hint, place) = self.ctx.accessibility().nodes.iter().find_map(|(_, n)| {
            let said = n.label().filter(|said| said.starts_with(position))?;
            Some((said.to_owned(), n.description().unwrap_or_default().to_owned(), n.bounds().unwrap()))
        }).expect("the workflow has a row");
        let shot = self.target.snapshot();
        let pixel = |x: u32, y: u32| shot.pixels[(y * shot.width + x) as usize] & 0x00ff_ffff;
        let (left, middle) = (place.x0 as u32, ((place.y0 + place.y1) / 2.) as u32);
        let ground = pixel(left + 6, middle);
        let column = |x: u32| (middle - 16..middle + 16).filter_map(move |y| Some((x, y, pixel(x, y))).filter(|p| p.2 != ground)).collect::<Vec<_>>();
        let from = (left + 7..left + 60).find(|&x| !column(x).is_empty()).expect("the row has a mark");
        let ink: Vec<_> = (from..).map(column).take_while(|ink| !ink.is_empty()).flatten().collect();
        let to = ink.last().unwrap().0;

        let below = place.y1 as u32 - 8 - (8. * self.scale) as u32..place.y1 as u32 - 8;
        let line = below.flat_map(|y| (to + 1..to + 1 + (80. * self.scale) as u32).map(move |x| pixel(x, y))).filter(|color| *color != ground).collect();

        // A ring in one of the colors, and whether something stands inside it.
        let near = |a: u32, b: cpui::Color| [(16, b.r), (8, b.g), (0, b.b)].iter()
            .all(|(shift, v)| (((a >> shift) & 0xff) as f32 - v * 255.).abs() <= 2.);
        let palette = self.host.theme.palette;
        let has = |color| ink.iter().any(|p| near(p.2, color));
        let radius = (to + 1 - from) as f32 / 2.;
        let filled = ink.iter().any(|p| (p.0 as f32 + 0.5 - from as f32 - radius).hypot(p.1 as f32 + 0.5 - (place.y0 + place.y1) as f32 / 2.) < radius * 0.5);
        let mark = match (has(palette.state_warning), has(segal_cpui::node_card::STATUS_ACTIVE_GREEN), has(palette.state_failed), filled) {
            (false, false, false, false) => ItemMark::Off,
            (true, false, false, false) => ItemMark::Stopped,
            (false, true, false, true) => ItemMark::Running,
            (true, false, false, true) => ItemMark::Attention,
            (false, false, true, true) => ItemMark::Failed,
            other => panic!("no mark of a state: {other:?}, {said}"),
        };
        Row { said, hint, place, mark, ink, line }
    }

    /// The row of the applied workflow.
    fn applied(&self) -> Row {
        self.row("2 / 2  ")
    }

    /// Whether its switch is disabled, and where it stands.
    fn switch(&self) -> (bool, Rect) {
        self.ctx.accessibility().nodes.iter().find_map(|(_, n)| {
            (n.role() == Role::Switch && n.label() == Some(NAME)).then(|| (n.is_disabled(), n.bounds().unwrap()))
        }).expect("the workflow has a switch")
    }

    /// The words of the tooltip that is open.
    fn tooltip(&self) -> String {
        let nodes = self.ctx.accessibility().nodes;
        let open: Vec<_> = nodes.iter().filter(|(_, n)| n.role() == Role::Tooltip).collect();
        assert_eq!(open.len(), 1);
        nodes.iter().find(|(id, _)| open[0].1.children().contains(id)).and_then(|(_, n)| n.value()).expect("its words").to_owned()
    }

    /// Rests the pointer on `row` and reads the tooltip.
    fn pointed(&mut self, row: &Row) -> String {
        self.ctx.input.pointer = Some((row.place.x0 as f32 + 15., row.place.y0 as f32 + 15.));
        self.frames(12, 60);
        let words = self.tooltip();
        self.ctx.input.pointer = None;
        self.frames(4, 60);
        words
    }
}

fn starts(row: &Row, detail: &str) {
    let rest = row.said.strip_prefix(&format!("2 / 2  {NAME}  {detail}")).unwrap_or_else(|| panic!("{detail}: {}", row.said));
    assert!(rest.starts_with("  ") || rest.starts_with('\n'), "{detail}: {}", row.said);
    assert!(row.hint.starts_with(&format!("{NAME}\n{detail}\n")), "{detail}: {}", row.hint);
}

#[test]
fn a_mark_alone_tells_the_state_and_the_words_stay_for_a_reader_and_the_tooltip() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let live = |count: usize| astarot_i18n::tr!(ng::sidebar::LIVE, live = count, count = 4).to_string();
    let idle = LiveAudienceSummary { translation_live: true, ..Default::default() };
    let capturing = LiveAudienceSummary { mic_live: true, mic_captions_live: true, ..Default::default() };
    let both = LiveAudienceSummary { translation_live: true, ..capturing.clone() };
    // A capture has no mark: the three states with one show what the nodes do.
    let states = [
        ("off", LiveAudienceSummary::default(), &[][..], astarot_i18n::tr!(ng::sidebar::OFF, count = 4).to_string(), ItemMark::Off),
        ("unknown", LiveAudienceSummary::default(), &[], ng::sidebar::UNKNOWN_SHORT.to_string(), ItemMark::Failed),
        ("stopped", idle.clone(), &[], format!("{}  {}", ng::MIC_IDLE, live(0)), ItemMark::Stopped),
        ("running", idle, &["tpl.tx"], format!("{}  {}", ng::MIC_IDLE, live(1)), ItemMark::Running),
        ("outside-stopped", capturing.clone(), &[], ng::sidebar::OUTSIDE_CAPTURE.to_string(), ItemMark::Stopped),
        ("outside", both, &["tpl.tx"], format!("{}  {}", ng::sidebar::OUTSIDE_CAPTURE, live(1)), ItemMark::Running),
        ("capturing", capturing, &NODES, format!("{}  {}", ng::CAPTURING, live(3)), ItemMark::Running),
    ];
    for scale in [100, 200] {
        let mut stage = Stage::new(&run, WorkflowTemplate::CaptionOnly, scale, true);
        let mut place = None;
        let mut marks = std::collections::BTreeMap::<String, _>::new();
        for (state, audience, on, detail, mark) in &states {
            stage.host.audience = audience.clone();
            // A stop that could not be confirmed leaves the state unknown.
            stage.host.projects.last_stop = (*state == "unknown").then_some((1, false));
            stage.turn_on(on);
            stage.frames(4, 60);
            save_offscreen_png(&stage.target, &format!("row-mark-{state}-scale{scale}.png"));
            let row = stage.applied();
            starts(&row, detail);
            assert_eq!(row.mark, *mark, "{state} at {scale}%");
            // Under the name: the icon of a microphone that captures, gray ones for what is on and
            // does not run, and words where the state is not known.
            let (mic, named) = (row.lit(PORT_AUDIO_COLOR), |words: &dyn std::fmt::Display| row.said.contains(&words.to_string()));
            assert_eq!((mic, named(&astarot_i18n::tr!(ng::sidebar::PARTS_LIVE, list = ""))), (audience.mic_live, audience.mic_live), "{state} at {scale}%");
            assert_eq!(named(&astarot_i18n::tr!(ng::sidebar::PARTS_IDLE, list = "")), *state == "capturing", "{state} at {scale}%");
            assert_eq!(row.line.is_empty(), !audience.mic_live && *state != "unknown", "{state} at {scale}%");
            // Neither the row, its switch nor its mark moves with the state.
            let (disabled, switch) = stage.switch();
            assert!(!disabled, "{state} at {scale}%");
            assert_eq!(place.get_or_insert((row.stand(), switch)), &(row.stand(), switch), "{state} at {scale}%");
            assert_eq!(marks.entry(format!("{mark:?}")).or_insert_with(|| row.ink.clone()), &row.ink, "{state} at {scale}%");
            // The state of the applied workflow marks no other row.
            assert_eq!(stage.row("1 / 2  ").mark, ItemMark::Off, "{state} at {scale}%");
            assert_eq!(stage.pointed(&row), row.hint, "{state} at {scale}%");
        }
        let place = place.unwrap();

        // A change on its way disables the switch, and only the words tell of it.
        let ready = stage.applied();
        stage.host.projects.busy = true;
        stage.frames(4, 60);
        let row = stage.applied();
        let pending = ng::sidebar::PENDING.to_string();
        assert!([&row.said, &row.hint].iter().all(|words| words.contains(&pending)), "{row:?}");
        assert!([&ready.said, &ready.hint].iter().all(|words| !words.contains(&pending)), "{ready:?}");
        assert_eq!((&row.ink, stage.switch()), (&ready.ink, (true, place.1)), "{scale}%");
        assert_eq!(stage.pointed(&row), row.hint, "{scale}%");
        stage.host.projects.busy = false;

        // A workflow that cannot be switched has the mark of something to put right.
        stage.host.audience = LiveAudienceSummary::default();
        stage.host.projects.saved[0].unresolved.push("external".into());
        stage.host.projects.active.as_mut().unwrap().unresolved.push("external".into());
        stage.frames(4, 60);
        let row = stage.applied();
        starts(&row, &ng::STATE_READ_ONLY.to_string());
        assert_eq!((row.mark, row.stand(), stage.switch()), (ItemMark::Attention, place.0, (true, place.1)), "{scale}%");
        assert!(!row.line.is_empty() && !row.lit(PORT_AUDIO_COLOR), "its few words: {scale}%");
        assert_eq!(stage.pointed(&row), row.hint, "{scale}%");

        // The Tab key opens the tooltip as the pointer does.
        for _ in 0..70 {
            stage.ctx.input.push_key(Key::Tab);
            stage.frames(4, 60);
            if focused_label(&stage.ctx) == row.said { break; }
        }
        assert_eq!(focused_label(&stage.ctx), row.said, "{scale}%");
        stage.frames(12, 60);
        assert_eq!(stage.tooltip(), row.hint, "{scale}%");
    }
    run.shutdown();
}

#[test]
fn a_capture_neither_moves_nor_changes_the_mark() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    // No path leads from a microphone to speech recognition here, so the row says nothing of a
    // capture that the speech recognition page starts.
    let mut stage = Stage::new(&run, WorkflowTemplate::Listening, 100, true);
    stage.turn_on(&["tpl.tx"]);
    stage.host.audience = LiveAudienceSummary { mic_live: true, translation_live: true, ..Default::default() };
    stage.frames(4, 60);
    let row = stage.applied();
    let count = stage.host.projects.saved[0].graph.nodes.len();
    starts(&row, &astarot_i18n::tr!(ng::sidebar::LIVE, live = 1, count = count).to_string());
    assert_eq!(row.mark, ItemMark::Running);

    // With motion on, the row stays as it is in every frame of a start and a stop.
    let idle = LiveAudienceSummary { translation_live: true, ..Default::default() };
    let mut stage = Stage::new(&run, WorkflowTemplate::CaptionOnly, 100, false);
    stage.turn_on(&NODES);
    stage.host.audience = idle.clone();
    stage.frames(20, 60);
    let before = stage.applied();
    assert!(before.said.contains(&ng::MIC_IDLE.to_string()), "{}", before.said);
    assert_eq!(before.mark, ItemMark::Running);
    assert!(!before.line.is_empty() && !before.lit(PORT_AUDIO_COLOR));
    let switch = stage.switch();
    stage.host.audience = LiveAudienceSummary { mic_live: true, mic_captions_live: true, ..Default::default() };
    for step in 0..12 {
        stage.frames(1, 40);
        let row = stage.applied();
        assert!(row.said.contains(&ng::CAPTURING.to_string()) && row.lit(PORT_AUDIO_COLOR), "{}", row.said);
        assert_eq!((row.place, stage.switch(), row.ink), (before.place, switch, before.ink.clone()), "frame {step}");
    }
    stage.host.audience = idle;
    stage.frames(1, 40);
    assert_eq!(stage.applied(), before);
    run.shutdown();
}

#[test]
fn reordered_workflow_rows_slide_one_row_and_snap_when_motion_is_reduced() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    // Two drawings of the same rows may round the edge of a corner differently.
    let same = |a: &[u32], b: &[u32]| {
        a.iter().zip(b).all(|(a, b)| a.to_le_bytes().iter().zip(b.to_le_bytes()).all(|(a, b)| a.abs_diff(b) <= 2))
    };
    // The sidebar at rest after each move, in the run with motion.
    let mut rest: Vec<Vec<u32>> = Vec::new();
    for reduced in [false, true] {
        let mut host = sidebar_host(&run);
        host.projects.saved.truncate(4);
        for (project, name) in host.projects.saved.iter_mut().zip(["字幕だけ", "配信用", "聞き取り", "おしゃべりAI"]) {
            project.name = name.into();
        }
        host.audience = LiveAudienceSummary::default();
        host.theme = host.theme.with_reduced_motion(reduced);
        let mut ctx = Context::new(host.theme.to_cpui_theme());
        ctx.set_window_focused(true);
        let mut target = offscreen_with_jp_fonts(host.width, host.height, 1.);
        let start = Instant::now();
        let mut ms = 0;
        // The rows as drawn, from the left edge to the end of the sidebar.
        let sidebar = |target: &Offscreen| {
            let snap = target.snapshot();
            let rows = snap.pixels.chunks(snap.width as usize).take(420);
            rows.flat_map(|row| row[..290].iter().copied()).collect::<Vec<_>>()
        };
        let mut shoot = |host: &mut LargeGraphHost, ctx: &mut Context, after: u64, key: Option<Key>, shot: &str| {
            ms += after;
            ctx.input.time = Some(start + Duration::from_millis(ms));
            if let Some(key) = key {
                ctx.input.push_key(key);
            }
            let output = ctx.frame(&mut target, host);
            if !shot.is_empty() {
                save_offscreen_png(&target, shot);
            }
            (sidebar(&target), output.repaint)
        };
        let mut frame = |host: &mut LargeGraphHost, ctx: &mut Context, after: u64, key: Option<Key>| {
            shoot(host, ctx, after, key, "")
        };
        let place = |ctx: &Context, name: &str| {
            let tree = ctx.accessibility();
            let row = tree.nodes.iter().find_map(|(_, n)| {
                (n.role() == Role::Button && n.label()?.contains(&format!("  {name}  "))).then(|| n.bounds()).flatten()
            });
            row.unwrap_or_else(|| panic!("no row for {name}")).y0
        };
        for _ in 0..4 {
            frame(&mut host, &mut ctx, 50, None);
        }
        let slots = ["字幕だけ", "配信用", "聞き取り"].map(|name| place(&ctx, name));
        let row = slots[1] - slots[0];
        assert_eq!(slots[2] - slots[1], row);

        // Focus the first saved workflow from the keyboard and pick it up.
        frame(&mut host, &mut ctx, 10, Some(Key::Tab));
        for _ in 0..200 {
            if focused_label(&ctx).contains("  字幕だけ  ") {
                break;
            }
            let key = if focused_label(&ctx).contains(" / 5  ") { Key::Down } else { Key::Tab };
            frame(&mut host, &mut ctx, 10, Some(key));
        }
        assert!(focused_label(&ctx).contains("  字幕だけ  "), "{}", focused_label(&ctx));
        frame(&mut host, &mut ctx, 10, Some(Key::Space));
        for _ in 0..5 {
            frame(&mut host, &mut ctx, 50, None);
        }
        let label = if reduced { "reduced" } else { "motion" };
        for (step, key) in [("down", Key::Down), ("up", Key::Up)] {
            // The key arrives with the first frame, and the times follow it.
            let mut shown = Vec::new();
            for (at, after) in [(0, 0), (40, 40), (80, 40), (120, 40), (160, 40), (240, 80)] {
                let shot = format!("reorder-{label}-{step}-{at:03}.png");
                let (pixels, more) = shoot(&mut host, &mut ctx, after, (at == 0).then_some(key), &shot);
                shown.push((at, pixels, more, place(&ctx, "字幕だけ"), place(&ctx, "配信用")));
            }
            // The picked row is in its new place on the first frame, and stays.
            let picked = if step == "down" { slots[1] } else { slots[0] };
            let passed = if step == "down" { slots[0] } else { slots[1] };
            assert!(shown.iter().all(|frame| frame.3 == picked), "{label} {step}");
            let last = shown.last().unwrap();
            assert!(!last.2, "{label} {step}: at rest after the motion");
            assert_eq!(last.4, passed);
            if reduced {
                // No frame differs from the rest: it looks as the run with motion ends.
                let settled = &rest[usize::from(step == "up")];
                for (at, pixels, more, _, to) in &shown {
                    assert!(same(pixels, settled) && !more && *to == passed, "{step}: did not snap at {at} ms");
                }
            } else {
                // One row in the theme's motion: on its way at 80 ms, home at 120 ms.
                let on_the_way = |at: u64| (shown.iter().find(|frame| frame.0 == at).unwrap().4 - passed).abs();
                assert!(on_the_way(0) > on_the_way(40) && on_the_way(40) > on_the_way(80), "{step}");
                assert!(on_the_way(80) > 0. && on_the_way(80) < row / 4., "{step}: {}", on_the_way(80));
                assert_eq!((on_the_way(120), on_the_way(160)), (0., 0.), "{step}");
                assert!(!same(&shown[0].1, &last.1) && same(&shown[3].1, &last.1), "{step}: the frames show the move and end at rest");
                rest.push(last.1.clone());
            }
        }
    }
    run.shutdown();
}

#[test]
fn row_and_cards_agree_when_one_of_two_mic_recognition_paths_is_off() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut stage = Stage::new(&run, WorkflowTemplate::CaptionOnly, 100, true);
    let mut extra = Vec::new();
    for project in [&mut stage.host.projects.saved[0], stage.host.projects.active.as_mut().unwrap()] {
        for id in ["tpl.mic", "tpl.asr", "tpl.caption"] {
            project.graph.set_node_enabled(id, true).unwrap();
        }
        let mic2 = project.graph.add_node("core.mic", [80, 320]).unwrap();
        let asr2 = project.graph.add_node("core.asr", [380, 320]).unwrap();
        project.graph.connect_ports(&mic2, "audio", &asr2, "audio").unwrap();
        project.graph.set_node_enabled(&mic2, false).unwrap();
        project.graph.set_node_enabled(&asr2, false).unwrap();
        if extra.is_empty() {
            extra.extend([mic2, asr2]);
        }
    }
    stage.host.audience = LiveAudienceSummary { mic_live: true, mic_captions_live: true, ..Default::default() };
    stage.frames(6, 60);
    save_offscreen_png(&stage.target, "2531-two-mic-paths.png");
    let row = stage.applied();
    let expected = format!("{}  {}", ng::CAPTURING, astarot_i18n::tr!(ng::sidebar::LIVE, live = 3, count = 6));
    starts(&row, &expected);
    assert_eq!(row.mark, ItemMark::Running);
    let outside = ng::OUTSIDE_CAPTURE.to_string();
    let tree = stage.ctx.accessibility();
    let outside_cards: Vec<_> = tree.nodes.iter().filter_map(|(_, n)| {
        let label = n.label()?;
        label.contains(&outside).then(|| label.to_owned())
    }).collect();
    assert!(outside_cards.is_empty(), "off mic->asr path must not claim outside capture: {outside_cards:?}");
    run.shutdown();
}
