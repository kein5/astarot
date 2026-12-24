//! The language preset of the whole workflow, in the bar over the canvas, over a real core.

use super::*;
use astarot_core::controller::messages::plan::node_values::TextSource;

/// The field with its menu, as a user finds them.
impl Desk {
    fn preset(&self, tab: &str) -> String {
        format!("{tab} {}", astarot_ui::language_names::preset(&self.project().languages_of(tab)))
    }

    fn preset_field(&self) -> String {
        format!("{}: {}", ng::workflow_preset::NAME, self.preset(&self.project().tab))
    }

    fn preset_item(&self, tab: &str) -> Option<Node> {
        self.find(Role::MenuItemCheckBox, &self.preset(tab))
    }

    fn open_presets(&mut self) {
        let field = self.preset_field();
        self.click_on(Role::Button, &field);
        self.frames(20);
        assert!(self.preset_item("1").is_some(), "{:#?}", self.labels());
    }

    fn choose_preset(&mut self, tab: &str) {
        self.open_presets();
        let at = Self::center(&self.preset_item(tab).unwrap());
        self.click(at);
        self.frames(20);
        assert!(self.preset_item(tab).is_none(), "a choice closes the menu");
    }

    /// The item that takes the languages of the settings.
    fn match_item(&self) -> Option<Node> {
        self.find(Role::MenuItem, &ng::workflow_preset::MATCH.to_string())
    }

    /// Whether the item can be pressed, and what it says of that.
    fn match_state(&mut self) -> (bool, String) {
        self.open_presets();
        let item = self.match_item().expect("a saved or new workflow has the item");
        self.key(Key::Escape);
        self.frames(20);
        (!item.is_disabled(), item.description().unwrap_or_default().to_owned())
    }

    /// Changes the languages of a preset in the settings, as the control panel does.
    fn set_languages(&mut self, tab: &str, yours: (&str, &str), theirs: (&str, &str)) {
        for (key, (language, country)) in [("selected_your_languages", yours), ("selected_target_languages", theirs)] {
            let setting = key.to_uppercase();
            let slot = json!({ "language": language, "country": country, "enable": true });
            self.run.realtime.send_request(&format!("/set/data/{key}"), Some(&json!({ tab: { "1": slot } })));
            self.until("the settings have the language", |desk| desk.config(&setting)[tab]["1"]["language"] == language);
        }
        self.frames(4);
    }

    /// The presets that the nodes hold themselves, in the order of `TextSource::ALL`.
    fn own_presets(&self) -> [Option<&'static str>; 4] {
        ["tx.mic", "tx.chat", "tx.speaker", "tx.ocr"].map(|id| self.node(id).own_languages())
    }

    fn says(&self, words: astarot_i18n::Key) -> bool {
        let words = words.to_string();
        self.ctx.accessibility().nodes.iter().any(|(_, n)| n.value() == Some(&words))
    }

    /// Goes on with Tab until the field has the keyboard.
    fn tab_to_preset_field(&mut self) {
        let field = self.preset_field();
        for _ in 0..120 {
            if focused_label(&self.ctx) == field {
                return;
            }
            self.key(Key::Tab);
        }
        panic!("Tab does not reach {field:?}");
    }
}

#[test]
fn the_bar_sets_the_language_preset_of_the_nodes_that_hold_none() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let core = Arc::clone(desk.run.realtime.backend().core());
    save_offscreen_png(&desk.target, "workflow-preset-rest.png");

    // The default workflow says that a choice goes to a copy, and it does.
    desk.open_presets();
    save_offscreen_png(&desk.target, "workflow-preset-menu.png");
    assert_eq!(desk.preset_item("1").unwrap().toggled(), Some(Toggled::True));
    assert_eq!(desk.preset_item("2").unwrap().toggled(), Some(Toggled::False));
    assert!(desk.says(ng::workflow_preset::MAKES_COPY) && !desk.says(ng::workflow_preset::NODES_KEEP));
    assert!(desk.match_item().is_none() && !desk.says(ng::workflow_preset::SETTINGS_LEAVE), "the default workflow has the languages of the settings");
    assert!(!desk.get(Role::Button, &ng::bar::EDIT_COPY.to_string()).is_disabled(), "the next step does not dim under the menu");
    desk.key(Key::Escape);
    assert_eq!((desk.app.node_graph().current_plan_id(), desk.project().tab.as_str()), (0, "1"));
    desk.choose_preset("2");
    assert_ne!(desk.app.node_graph().current_plan_id(), 0);
    assert_eq!((desk.project().tab.as_str(), desk.own_presets()), ("2", [None; 4]));

    // A node with a preset of its own keeps it, and the menu says so.
    desk.open(TRANSLATE);
    desk.click_on(Role::ComboBox, &field(TRANSLATE, ng::LANGUAGE_TAB));
    desk.frames(20);
    let three = desk.preset("3");
    desk.click_on(Role::ListBoxOption, &three);
    assert_eq!(desk.own_presets(), [Some("3"), None, None, None]);
    desk.open_presets();
    assert!(desk.says(ng::workflow_preset::NODES_KEEP) && !desk.says(ng::workflow_preset::MAKES_COPY));
    assert!(desk.says(ng::workflow_preset::SETTINGS_LEAVE));
    save_offscreen_png(&desk.target, "workflow-preset-nodes-keep.png");
    desk.key(Key::Escape);
    desk.frames(20);
    desk.choose_preset("1");
    assert_eq!((desk.project().tab.as_str(), desk.own_presets()), ("1", [Some("3"), None, None, None]));

    // Each choice is one edit, and the one in use is none.
    desk.choose_preset("1");
    desk.key(Key::Undo);
    assert_eq!((desk.project().tab.as_str(), desk.own_presets()[0]), ("2", Some("3")));
    desk.key(Key::Undo);
    assert_eq!((desk.project().tab.as_str(), desk.own_presets()[0]), ("2", None));
    desk.key(Key::Redo);

    // It takes effect once it is saved and applied, and the common settings keep their preset.
    let name = desk.project().name;
    desk.click_on(Role::Button, &flow_text::SAVE_PLAN.to_string());
    desk.until("the workflow is saved", |desk| desk.find(Role::Button, &ng::APPLY_ROUTE.to_string()).is_some_and(|apply| !apply.is_disabled()));
    let saved = core.saved_projects().into_iter().find(|saved| saved.name == name).unwrap();
    assert_eq!(TextSource::ALL.map(|source| saved.preset_of(source)), ["3", "2", "2", "2"]);
    desk.click_on(Role::Button, &ng::APPLY_ROUTE.to_string());
    desk.until("the workflow is applied", |_| core.active_project().as_ref() == Some(&saved));
    assert_eq!(desk.config("SELECTED_TAB_NO"), json!("1"));
    desk.done();
}

#[test]
fn a_saved_workflow_takes_the_languages_of_the_settings_and_nothing_else() {
    use astarot_core::config::keys::SELECTED_TRANSLATION_ENGINES as ENGINES;
    use astarot_ui::language_settings::LOCAL_ENGINE;
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let core = Arc::clone(desk.run.realtime.backend().core());
    let saved = |id: u64| core.saved_projects().into_iter().find(|saved| saved.id == id).unwrap();
    let other = core.save_project(core.default_project().duplicate("字幕用".into())).unwrap();
    // Its microphone is on preset 2 and the rest on preset 3. Preset 1, which nothing uses, has a
    // translator that the settings do not have.
    let (local, mut deepl) = (core.config().read(ENGINES), core.config().read(ENGINES));
    deepl.set("1", "DeepL_API");
    core.config().store_computed(ENGINES, deepl);
    let mut first = core.default_project().duplicate("配信用".into());
    core.config().store_computed(ENGINES, local);
    first.tab = "3".into();
    assert!(first.graph.nodes.iter_mut().find(|node| node.id == "tx.mic").unwrap().set_own(&NodeValue::Languages("2".into())));
    let first = core.save_project(first).unwrap();
    assert!(core.activate_workflow(first.clone(), core.revoke_delivery()));
    desk.show_workflow("配信用");
    assert_eq!(desk.app.node_graph().current_plan_id(), first.id);
    assert_eq!(desk.match_state(), (false, ng::workflow_preset::MATCHED.to_string()));

    desk.set_languages("2", ("English", "United Kingdom"), ("Korean", "South Korea"));
    assert_eq!(desk.match_state(), (true, ng::workflow_preset::MATCH_EFFECT.to_string()));
    desk.set_languages("1", ("Korean", "South Korea"), ("Japanese", "Japan"));
    let languages = |project: &Project| ["1", "2", "3"].map(|tab| project.languages_of(tab));
    let (before, now) = (["Japanese → English"; 3], ["Korean → Japanese", "English → Korean", "Japanese → English"]);
    assert_eq!((languages(&core.default_project()), languages(&desk.project())), (now.map(str::to_owned), before.map(str::to_owned)));
    assert_eq!(desk.match_state(), (true, ng::workflow_preset::MATCH_EFFECT.to_string()));

    // By the keyboard, below the three presets.
    desk.tab_to_preset_field();
    desk.key(Key::Enter);
    desk.frames(20);
    save_offscreen_png(&desk.target, "workflow-preset-match.png");
    let item = ng::workflow_preset::MATCH.to_string();
    for _ in 0..4 {
        if focused_label(&desk.ctx) != item {
            desk.key(Key::Down);
        }
    }
    assert_eq!(focused_label(&desk.ctx), item);
    desk.key(Key::Enter);
    desk.frames(20);
    assert!(desk.match_item().is_none(), "the choice closes the menu");
    save_offscreen_png(&desk.target, "workflow-preset-matched.png");

    let matched = desk.project();
    assert_eq!(languages(&matched), now);
    assert_eq!(["1", "2", "3"].map(|tab| matched.engine_of(tab)), ["DeepL_API", LOCAL_ENGINE, LOCAL_ENGINE]);
    assert_eq!((&matched.tab, &matched.graph, &matched.routes, matched.files), (&first.tab, &first.graph, &first.routes, first.files));
    assert_eq!(desk.match_state(), (false, ng::workflow_preset::MATCHED.to_string()));
    // It is one edit, and what is saved and applied waits for the user.
    desk.key(Key::Undo);
    assert_eq!(desk.project(), first);
    desk.key(Key::Redo);
    assert_eq!(desk.project(), matched);
    assert_eq!((core.active_project().as_ref(), saved(first.id)), (Some(&first), first.clone()));

    desk.click_on(Role::Button, &flow_text::SAVE_PLAN.to_string());
    desk.until("the workflow is saved", |_| saved(first.id).revision > first.revision);
    assert_eq!(core.active_project().as_ref(), Some(&first));
    desk.until("the workflow can be applied", |desk| desk.find(Role::Button, &ng::APPLY_ROUTE.to_string()).is_some_and(|apply| !apply.is_disabled()));
    desk.click_on(Role::Button, &ng::APPLY_ROUTE.to_string());
    let stop = flow_text::APPLY_PLAN.to_string();
    desk.until("the question is asked", |desk| desk.find(Role::Button, &stop).is_some());
    desk.click_on(Role::Button, &stop);
    desk.until("the workflow is applied", |_| core.active_project().is_some_and(|active| active.revision > first.revision));
    assert_eq!(languages(&core.active_project().unwrap()), now);
    assert_eq!(saved(other.id), other, "the other workflow stays as it was");
    desk.done();
}

#[test]
fn a_workflow_whose_translator_the_settings_left_says_why_it_cannot_take_their_languages() {
    use astarot_core::config::keys::SELECTED_TRANSLATION_ENGINES as ENGINES;
    use astarot_ui::language_settings::LOCAL_ENGINE;
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let core = Arc::clone(desk.run.realtime.backend().core());
    let config = core.config();
    let mut engines = config.read(ENGINES);
    engines.set("1", "DeepL_API");
    config.store_computed(ENGINES, engines);
    let deepl = core.save_project(core.default_project().duplicate("配信用".into())).unwrap();
    desk.show_workflow("配信用");
    assert_eq!(desk.app.node_graph().current_plan_id(), deepl.id);

    // DeepL has no Hindi, so the core gives the preset the local translator.
    desk.set_languages("1", ("Japanese", "Japan"), ("Hindi", "India"));
    desk.until("the local translator", |_| config.read(ENGINES).engine("1") == LOCAL_ENGINE);
    desk.frames(4);
    assert_eq!(desk.match_state(), (false, ng::workflow_preset::OTHER_TRANSLATOR.to_string()));
    desk.open_presets();
    save_offscreen_png(&desk.target, "workflow-preset-other-translator.png");
    let at = Desk::center(&desk.match_item().unwrap());
    desk.click(at);
    desk.frames(20);
    assert_eq!(desk.project(), deepl);
    desk.key(Key::Escape);
    desk.frames(20);

    // Only a preset that the workflow uses counts: with all of its sources on another one, the
    // languages can be taken.
    desk.choose_preset("2");
    assert_eq!(desk.match_state(), (true, ng::workflow_preset::MATCH_EFFECT.to_string()));
    desk.done();
}

#[test]
fn your_language_counts_and_one_that_a_preset_has_switched_off_does_not() {
    let _lang = astarot_i18n::testing::use_language("en");
    for (width, height, scaling) in [(1280.0, 720.0, 100), (640.0, 560.0, 100), (1280.0, 720.0, 200)] {
        let mut desk = Desk::sized(width, height, scaling);
        let core = Arc::clone(desk.run.realtime.backend().core());
        desk.edit_a_copy();
        let mut targets = desk.config("SELECTED_TARGET_LANGUAGES");
        assert_eq!(targets["1"]["2"]["enable"], false);
        targets["1"]["2"] = json!({ "language": "Korean", "country": "South Korea", "enable": false });
        core.config().set("SELECTED_TARGET_LANGUAGES", targets).unwrap();
        desk.frames(4);
        assert_eq!(desk.match_state(), (false, ng::workflow_preset::MATCHED.to_string()));
        let mut yours = desk.config("SELECTED_YOUR_LANGUAGES");
        yours["1"]["1"] = json!({ "language": "French", "country": "France", "enable": true });
        core.config().set("SELECTED_YOUR_LANGUAGES", yours).unwrap();
        desk.frames(4);
        assert_eq!(desk.match_state(), (true, ng::workflow_preset::MATCH_EFFECT.to_string()));

        // The window has room for all of the item.
        desk.open_presets();
        save_offscreen_png(&desk.target, &format!("workflow-preset-match-{width}-{scaling}.png"));
        let row = desk.match_item().unwrap().bounds().unwrap();
        assert!(row.x0 >= 0.0 && row.x1 <= f64::from(width) && row.y1 <= f64::from(height), "{width}x{height} {scaling}%: {row:?}");
        desk.done();
    }
}

#[test]
fn the_control_panel_says_which_languages_the_applied_workflow_uses_where_the_languages_are_changed() {
    use astarot_i18n::keys::main_page;
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::sized(480.0, 960.0, 100);
    let core = Arc::clone(desk.run.realtime.backend().core());
    let panel = astarot_ui::settings::control_panel_window();
    desk.ctx.set_windows(panel, &[cpui::Window::MAIN, panel]);
    let row = main_page::LANGUAGE_SETTINGS.to_string();
    let languages = |desk: &Desk| desk.ctx.accessibility().nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label().is_some_and(|label| label.starts_with(&row))).map(|(_, n)| n.clone());
    desk.until("the languages are read", |desk| languages(desk).is_some());
    let at = Desk::center(&languages(&desk).unwrap());
    desk.click(at);
    desk.until("the languages open", |desk| desk.find(Role::ComboBox, &main_page::YOUR_LANGUAGE.to_string()).is_some());

    // The default workflow follows what is changed here, so nothing is said.
    let heading = ng::workflow_preset::NAME.to_string();
    let says = |desk: &Desk, words: &str| desk.ctx.accessibility().nodes.iter().any(|(_, n)| n.value() == Some(words));
    let told = |desk: &Desk, words: &str| says(desk, &heading) && says(desk, words);
    assert!(!says(&desk, &heading));

    let plan = core.save_project(core.default_project().duplicate("字幕のみ".into())).unwrap();
    let words = astarot_ui::language_names::preset(&plan.languages());
    assert!(core.select_project(plan.clone(), core.delivery_epoch()));
    desk.until("the panel names the languages", |desk| told(desk, &words));
    save_offscreen_png(&desk.target, "workflow-languages-panel.png");
    // Those of the default workflow are changed under a name that says so.
    let of_default = astarot_i18n::keys::companion::DEFAULT_LANGUAGES.to_string();
    assert!(languages(&desk).is_none());
    assert!(desk.labels().iter().any(|label| label.starts_with(&of_default)));

    // Another language in the settings leaves the workflow, and what is said of it, as they were.
    let mut yours = desk.config("SELECTED_YOUR_LANGUAGES");
    (yours["1"]["1"]["language"], yours["1"]["1"]["country"]) = (json!("Korean"), json!("South Korea"));
    core.config().set("SELECTED_YOUR_LANGUAGES", yours).unwrap();
    desk.frames(20);
    assert_ne!(core.default_project().languages(), plan.languages());
    assert!(core.active_project().as_ref() == Some(&plan) && told(&desk, &words));

    assert!(core.select_project(core.default_project(), core.delivery_epoch()));
    desk.until("the default workflow is applied again", |desk| languages(desk).is_some());
    desk.done();
}

#[test]
fn the_menu_works_by_keyboard_and_what_is_done_in_it_does_not_reach_the_graph() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    desk.edit_a_copy();
    let body = desk.on_card("tx.mic", 100.0, 62.0);
    desk.click(body);
    let drawer = DetailDrawer::Node("tx.mic".into());
    assert_eq!(desk.app.node_graph().drawer, drawer);
    desk.choose_preset("3");

    desk.tab_to_preset_field();
    desk.key(Key::Enter);
    desk.frames(20);
    assert!(desk.preset_item("1").is_some());
    // Undo and the keys of the graph wait while it is open.
    let camera = desk.camera();
    desk.key(Key::Undo);
    desk.typed("+");
    assert_eq!((desk.project().tab.as_str(), desk.camera()), ("3", camera));
    desk.key(Key::Escape);
    desk.frames(20);
    assert!(desk.preset_item("1").is_none());
    assert_eq!(desk.app.node_graph().drawer, drawer, "Escape closes the menu alone");
    assert_eq!(focused_label(&desk.ctx), desk.preset_field());

    desk.key(Key::Enter);
    desk.frames(20);
    let second = desk.preset("2");
    for _ in 0..3 {
        if focused_label(&desk.ctx) != second {
            desk.key(Key::Down);
        }
    }
    assert_eq!(focused_label(&desk.ctx), second);
    desk.key(Key::Enter);
    desk.frames(20);
    assert_eq!((desk.project().tab.as_str(), desk.preset_item("1").is_none()), ("2", true));

    // A press beside the menu closes it and does nothing else, on the switch of a card as well.
    let switch = desk.on_card("tx.speaker", 260.0, 20.0);
    let project = desk.project();
    let view = desk.app.node_graph().canvas.viewport;
    let empty = (view.x + 100.0, view.y + view.h - 60.0);
    for (from, to) in [(empty, empty), (empty, (empty.0 + 70.0, empty.1 - 30.0)), (switch, switch)] {
        desk.open_presets();
        desk.drag(from, to);
        desk.frames(20);
        assert!(desk.preset_item("1").is_none());
        assert_eq!((desk.camera(), &desk.app.node_graph().drawer, desk.project() == project), (camera, &drawer, true));
    }
    // The next press is the graph's again.
    desk.click(empty);
    assert_eq!(desk.app.node_graph().drawer, DetailDrawer::Closed);
    desk.click(switch);
    assert_ne!(desk.project(), project, "the switch is where the test pressed");
    desk.done();
}

#[test]
fn the_field_stands_at_the_end_of_the_bar_beside_its_commands_in_both_languages() {
    for lang in ["ja", "en"] {
        let _lang = astarot_i18n::testing::use_language(lang);
        // The width, the height, the UI size, and whether the name of the field stands beside it.
        for (width, height, scaling, named) in [(1280.0, 720.0, 100, true), (960.0, 720.0, 100, false), (640.0, 560.0, 100, false), (1280.0, 900.0, 150, false), (1280.0, 720.0, 200, false), (2560.0, 1440.0, 200, true)] {
            let at = format!("{lang} {width}x{height} {scaling}%");
            let mut desk = Desk::sized(width, height, scaling);
            save_offscreen_png(&desk.target, &format!("workflow-preset-{lang}-{width}-{scaling}.png"));
            let field = desk.get(Role::Button, &desk.preset_field()).bounds().unwrap();
            let canvas = desk.app.node_graph().canvas.viewport;
            // The bar keeps as far from the end of the graph as from its start, where the open
            // workflow has its mark 12 px inside its island.
            let mark = desk.get(Role::Image, &ng::bar::APPLIED.to_string()).bounds().unwrap();
            let (start, end) = (mark.x0 as f32 - 12.0 - canvas.x, canvas.x + canvas.w - field.x1 as f32);
            assert!((start - end).abs() <= 1.5, "{at}: {start} {end}");
            assert!((field.y1 as f32) <= canvas.y, "{at}: {field:?} {canvas:?}");
            for beside in [ng::bar::EDIT_COPY, ng::stage2::ADD_NODE, ng::SEARCH_LIST] {
                let button = desk.get(Role::Button, &beside.to_string()).bounds().unwrap();
                assert!(button.x1 <= field.x0 || button.y1 <= field.y0, "{at}: {button:?} {field:?}");
            }
            assert_eq!(desk.says(ng::workflow_preset::NAME), named, "{at}");
            // The menu shows all of its rows.
            desk.open_presets();
            for tab in ["1", "2", "3"] {
                let row = desk.preset_item(tab).unwrap().bounds().unwrap();
                assert!(row.x0 >= 0.0 && row.x1 <= f64::from(width) && row.y1 <= f64::from(height), "{at}: {row:?}");
            }
            desk.done();
        }
    }
}

#[test]
fn a_low_window_scrolls_the_field_into_view_by_tab() {
    let _lang = astarot_i18n::testing::use_language("en");
    let mut desk = Desk::sized(640.0, 500.0, 200);
    // The line above the graph has the open workflow. The field stands on the next one.
    let line = desk.get(Role::Button, &ng::bar::EDIT_COPY.to_string()).bounds().unwrap();
    let place = |desk: &Desk| desk.get(Role::Button, &desk.preset_field()).bounds().unwrap();
    let seen = |desk: &Desk| place(desk).y0 >= 0.0 && place(desk).y1 as f32 <= desk.app.node_graph().canvas.viewport.y;
    assert!(place(&desk).y0 >= line.y1 && !seen(&desk), "{:?}", place(&desk));
    desk.tab_to_preset_field();
    desk.frames(20);
    let field = place(&desk);
    save_offscreen_png(&desk.target, "workflow-preset-low.png");
    assert!(seen(&desk) && field.x0 >= 0.0 && field.x1 <= 640.0, "{field:?}");
    desk.key(Key::Enter);
    desk.frames(20);
    assert!(desk.preset_item("2").is_some());
    desk.done();
}

#[test]
fn a_workflow_that_takes_no_edit_keeps_the_field_off() {
    let _lang = astarot_i18n::testing::use_language("ja");
    let run = TestRealtime::start();
    let mut host = sidebar_host(&run);
    let mut ctx = Context::new(host.theme.to_cpui_theme());
    let mut target = offscreen_with_jp_fonts(1280.0, 720.0, 1.0);
    let field = format!("{}: 1 {}", ng::workflow_preset::NAME, astarot_ui::language_names::preset(&host.projects.default.languages_of("1")));
    let second = format!("2 {}", astarot_ui::language_names::preset(&host.projects.default.languages_of("2")));
    let find = |ctx: &Context, label: &str| ctx.accessibility().nodes.iter().find(|(_, n)| n.label() == Some(label) && n.role() != Role::Label).map(|(_, n)| n.clone());
    let press = |ctx: &mut Context, target: &mut Offscreen, host: &mut LargeGraphHost| {
        ctx.input.pointer = Some(Desk::center(&find(ctx, &field).unwrap()));
        for (pressed, released) in [(false, false), (true, false), (false, true), (false, false)] {
            (ctx.input.pressed, ctx.input.down, ctx.input.released) = (pressed, pressed, released);
            let _ = ctx.frame(target, host);
        }
        for _ in 0..4 {
            let _ = ctx.frame(target, host);
        }
    };
    for _ in 0..3 {
        let _ = ctx.frame(&mut target, &mut host);
    }
    // An open menu goes as soon as the workflows are busy, and nothing opens until they are not.
    press(&mut ctx, &mut target, &mut host);
    assert!(find(&ctx, &second).is_some());
    host.projects.busy = true;
    for _ in 0..3 {
        let _ = ctx.frame(&mut target, &mut host);
    }
    assert!(find(&ctx, &second).is_none() && find(&ctx, &field).unwrap().is_disabled());
    press(&mut ctx, &mut target, &mut host);
    assert!(find(&ctx, &second).is_none());
    host.projects.busy = false;
    for _ in 0..3 {
        let _ = ctx.frame(&mut target, &mut host);
    }
    assert!(find(&ctx, &second).is_none() && !find(&ctx, &field).unwrap().is_disabled());
    // The same for a node that this version does not know.
    host.projects.default.unresolved = vec!["future.node".into()];
    for _ in 0..3 {
        let _ = ctx.frame(&mut target, &mut host);
    }
    assert!(find(&ctx, &field).unwrap().is_disabled());
    drop(host);
    run.shutdown();
}

/// The user put another translator in the settings, or the core did because it could not use the
/// one there. Only the first stops the translations of the workflow that is on.
#[test]
fn the_bar_tells_the_local_translator_the_core_chose_from_a_change_of_the_users() {
    use astarot_core::config::keys::SELECTED_TRANSLATION_ENGINES as ENGINES;
    use astarot_ui::language_settings::LOCAL_ENGINE;
    let _lang = astarot_i18n::testing::use_language("ja");
    let mut desk = Desk::new();
    let core = Arc::clone(desk.run.realtime.backend().core());
    let config = core.config();
    // DeepL with no key, as it is once the key is gone.
    let deepl = || {
        let mut engines = config.read(ENGINES);
        engines.set("1", "DeepL_API");
        config.store_computed(ENGINES, engines);
    };
    deepl();
    let saved = core.save_project(core.default_project().duplicate("配信用".into())).unwrap();
    assert!(core.activate_workflow(saved.clone(), core.revoke_delivery()));
    desk.until("the workflow is listed", |desk| desk.workflow("配信用").is_some());
    desk.show_workflow("配信用");
    assert_eq!(desk.app.node_graph().current_plan_id(), saved.id);
    let said = |desk: &mut Desk| {
        desk.frames(4);
        [flow_text::PROVIDER_CHANGED, flow_text::LOCAL_STANDS_IN].map(|words| desk.says(words))
    };
    assert_eq!(said(&mut desk), [false, false]);

    desk.run.realtime.send_request("/set/data/selected_translation_engines", Some(&json!({ "1": LOCAL_ENGINE })));
    desk.until("the user's change", |_| config.read(ENGINES).engine("1") == LOCAL_ENGINE);
    assert_eq!(said(&mut desk), [true, false]);

    deepl();
    core.update_translation_engine_and_list();
    assert_eq!(config.read(ENGINES).engine("1"), LOCAL_ENGINE);
    assert_eq!(said(&mut desk), [false, true]);
    save_offscreen_png(&desk.target, "local-stands-in.png");
    desk.done();
}
