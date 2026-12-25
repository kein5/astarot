//! A card whose node is on and does nothing says why at its foot, and leads to where that is
//! changed (decided on 2026-12-24), over a real core.
use super::*;
use astarot_core::config::keys;
use astarot_core::controller::messages::plan::free_graph::ports_for_kind;
use ng::idle as words;

struct Desk {
    app: SettingsApp,
    ctx: Context,
    target: Offscreen,
    run: TestRealtime,
}

impl Desk {
    /// The app with one workflow that is on and shown. Every node of it is on.
    fn new() -> Self {
        let run = TestRealtime::start();
        let core = run.realtime.backend().core();
        let mut project = core.default_project().duplicate("Captions".into());
        project.graph = WorkflowTemplate::CaptionOnly.build_graph("1");
        let file = project.graph.add_node("core.file.txt", [40, 400]).unwrap();
        let (text, input) = (ports_for_kind("core.asr").1[0].id, ports_for_kind("core.file.txt").0[0].id);
        project.graph.connect_ports("tpl.asr", text, &file, input).unwrap();
        for node in &mut project.graph.nodes {
            node.settings.insert("enabled".into(), true.into());
        }
        let saved = core.save_project(project).unwrap();
        assert!(core.activate_workflow(saved.clone(), core.revoke_delivery()));
        assert_eq!(core.running_workflow(), Some(saved));
        let platform = Platform::noop("0.10.0-test", true);
        let app = SettingsApp::new(run.realtime.config(), platform, jp_font_config())
            .with_graph_workspace(true)
            .with_realtime(Arc::clone(&run.realtime))
            .with_close_config_on_exit(false)
            .with_bench_disabled();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut desk = Self { app, ctx, target: offscreen_with_jp_fonts(1280., 720., 1.), run };
        desk.until("the workflow has a row", |desk| desk.button("2 / 2  Captions").is_some());
        desk.press("2 / 2  Captions");
        desk
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < TIMEOUT, "{what}: {:#?}", self.labels());
            step_frames(&mut self.ctx, &mut self.target, &mut self.app, 1);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn labels(&self) -> Vec<String> {
        let tree = self.ctx.accessibility();
        tree.nodes.iter().filter(|(_, n)| n.role() == Role::Button).filter_map(|(_, n)| n.label().map(str::to_owned)).collect()
    }

    fn button(&self, start: &str) -> Option<String> {
        self.labels().into_iter().find(|label| label.starts_with(start))
    }

    fn press(&mut self, start: &str) {
        let label = self.button(start).unwrap_or_else(|| panic!("no {start:?} in {:#?}", self.labels()));
        click_access_node(&mut self.ctx, &mut self.target, &mut self.app, &label);
    }

    fn key(&mut self, key: Key) {
        self.ctx.input.push_key(key);
        step_frames(&mut self.ctx, &mut self.target, &mut self.app, 1);
        self.ctx.input.keys.clear();
        step_frames(&mut self.ctx, &mut self.target, &mut self.app, 2);
    }
}

fn opens(page: PageId) -> String {
    tr!(ng::SETUP_OPEN_PAGE, page = page.label().to_string()).to_string()
}

fn way(to: String, detail: astarot_i18n::Key) -> impl Fn(&Desk) -> Option<String> {
    let (start, end) = (format!("{to} · "), detail.to_string());
    move |desk| desk.labels().into_iter().find(|label| label.starts_with(&start) && label.ends_with(&end))
}

#[test]
fn the_words_at_the_foot_of_a_still_card_lead_to_the_setting_that_keeps_it_still() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let captions = way(opens(PageId::Vr), words::CAPTIONS_DETAIL);
    desk.until("the card says why", |desk| captions(desk).is_some());
    save_offscreen_png(&desk.target, "idle.png");
    let label = captions(&desk).unwrap();
    // The row of the default workflow, which is not on, has no such words.
    assert!(desk.labels().iter().filter(|label| label.contains(&words::CAPTIONS.to_string())).count() == 1, "{:#?}", desk.labels());
    desk.press(&label);
    assert_eq!(desk.app.settings_frame().page(), PageId::Vr);
    // Turned on, it keeps nothing still any more, and the input is what is off.
    let config = Arc::clone(desk.run.realtime.backend().core().config());
    config.set("OVERLAY_DESKTOP", json!(true)).unwrap();
    assert!(config.overlay().desktop);
    // The row of the open workflow leads back to the graph.
    let row = desk.button("2 / 2").unwrap();
    desk.press(&row);
    desk.until("the words are gone", |desk| desk.button("2 / 2").is_some() && captions(desk).is_none());
    desk.run.shutdown();
}

#[test]
fn the_keyboard_and_the_details_lead_there_too_and_saving_starts_with_its_folder() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let open = words::FILES_OPEN.to_string();
    let saving = way(open.clone(), words::FILES_DETAIL);
    desk.until("the card says why", |desk| saving(desk).is_some());
    let label = saving(&desk).unwrap();
    // Each of the three ways opens the dialog with the folder over the graph.
    let folder_is_asked = |desk: &mut Desk| {
        let field = astarot_i18n::keys::io_flow::FILE_FOLDER.to_string();
        let shown = |desk: &Desk| desk.ctx.accessibility().nodes.iter().any(|(_, n)| n.role() == Role::TextInput && n.label() == Some(&field));
        desk.until("the folder is asked for", shown);
        desk.key(Key::Escape);
        desk.until("the dialog is closed", |desk| !shown(desk));
    };
    desk.press(&label);
    folder_is_asked(&mut desk);

    // A press on the card opens its details, which say the same in full.
    let title = display_kind_name("core.file.txt");
    let card = desk.labels().into_iter().find(|label| label.contains(&words::FILES.to_string()) && label.contains(&title)).unwrap();
    desk.press(&card);
    desk.until("the details have the button", |desk| desk.labels().contains(&open));
    assert!(desk.ctx.accessibility().nodes.iter().any(|(_, n)| n.label().is_some_and(|l| l.contains(&words::FILES_DETAIL.to_string()) && l.contains(&words::FILES.to_string()))));
    let at = desk.ctx.accessibility().nodes.iter().find(|(_, n)| n.label() == Some(open.as_str())).unwrap().1.bounds().unwrap();
    click_at(&mut desk.ctx, &mut desk.target, &mut desk.app, ((at.x0 + at.x1) / 2.) as f32, ((at.y0 + at.y1) / 2.) as f32);
    folder_is_asked(&mut desk);

    // From the card, Tab goes to its words, and Enter follows them.
    desk.key(Key::Escape);
    let mut before = String::new();
    for _ in 0..80 {
        if focused_label(&desk.ctx) == label {
            break;
        }
        before = focused_label(&desk.ctx);
        desk.key(Key::Tab);
    }
    assert_eq!(focused_label(&desk.ctx), label);
    assert!(before.contains(&title) && before.contains(&words::FILES.to_string()), "{before}");
    desk.key(Key::Enter);
    folder_is_asked(&mut desk);
    desk.run.shutdown();
}

#[test]
fn a_workflow_that_is_off_explains_nothing() {
    let _language = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let captions = way(opens(PageId::Vr), words::CAPTIONS_DETAIL);
    desk.until("the card says why", |desk| captions(desk).is_some());
    stop_all(&mut desk.ctx, &mut desk.target, &mut desk.app);
    let core = Arc::clone(desk.run.realtime.backend().core());
    desk.until("everything is off", |desk| core.running_workflow().is_none() && captions(desk).is_none());
    assert!(!core.config().read(keys::SEND_MESSAGE_TO_VRC));
    desk.run.shutdown();
}
