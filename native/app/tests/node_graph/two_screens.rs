//! Stop all on the desktop while the panel inside VR starts and stops too. It has a flow of its
//! own over the same core.
use super::*;
use std::cell::RefCell;
use std::rc::Rc;

use astarot_core::config::keys;
use astarot_platform::{AppCommand, HotkeyId};
use astarot_ui::io_flow::{IoFlow, ProjectAction};

/// The app, and what happens right after the stop it begins, before it can see how that ends.
struct AndThen {
    app: SettingsApp,
    epoch: u64,
    then: Option<Box<dyn FnOnce()>>,
}

impl App for AndThen {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.app.ui(ui);
        let epoch = self.app.realtime().unwrap().backend().core().delivery_epoch();
        if epoch != self.epoch
            && let Some(then) = self.then.take()
        {
            then();
        }
    }
}

struct Desk {
    ctx: Context,
    target: Offscreen,
    app: Option<SettingsApp>,
}

impl Desk {
    fn new(run: &TestRealtime) -> Self {
        let app = run.build_app();
        let mut ctx = Context::new(app.theme().to_cpui_theme());
        ctx.set_window_focused(true);
        let mut desk = Self { ctx, target: offscreen_with_jp_fonts(1280., 720., 1.), app: Some(app) };
        desk.frames(6);
        desk
    }

    fn app(&mut self) -> &mut SettingsApp {
        self.app.as_mut().unwrap()
    }

    fn frames(&mut self, count: u32) {
        step_frames(&mut self.ctx, &mut self.target, self.app.as_mut().unwrap(), count);
    }

    /// Stops everything, and does `then` before the app looks how that ends.
    fn stop_all(&mut self, then: impl FnOnce() + 'static) {
        self.app().apply_command(AppCommand::Hotkey(HotkeyId("stop_all".into())));
        self.frames(2);
        assert!(stop_question(&self.ctx).is_some());
        advance_time(&mut self.ctx, Duration::from_millis(500));
        self.frames(1);
        self.ctx.input.push_key(Key::Enter);
        let app = self.app.take().unwrap();
        let epoch = app.realtime().unwrap().backend().core().delivery_epoch();
        let mut stop = AndThen { app, epoch, then: Some(Box::new(then)) };
        let _ = self.ctx.frame(&mut self.target, &mut stop);
        assert!(stop.then.is_none(), "Enter confirms the stop");
        self.app = Some(stop.app);
    }

    fn settle(&mut self) {
        let deadline = Instant::now() + TIMEOUT;
        while self.app().poll_project_switch().is_some() {
            assert!(Instant::now() < deadline, "the desktop's stop never ended");
            std::thread::yield_now();
        }
        self.frames(2);
    }

    fn has(&self, key: astarot_i18n::Key) -> bool {
        self.ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some(&key.to_string()))
    }
}

/// The panel's own flow over the core of `run`.
#[derive(Clone)]
struct Panel(Arc<RealtimeController>, Rc<RefCell<IoFlow>>);

impl Panel {
    fn new(run: &TestRealtime) -> Self {
        Self(run.realtime.clone(), Rc::default())
    }

    fn switch(&self, action: ProjectAction) {
        self.1.borrow_mut().switch(&self.0, action);
    }

    fn finish(&self) {
        let deadline = Instant::now() + TIMEOUT;
        while self.1.borrow_mut().finish_switch(&self.0) {
            assert!(Instant::now() < deadline, "the switch inside VR never ended");
            std::thread::yield_now();
        }
    }
}

/// Waits until the stop that began has turned translation off.
fn translation_turns_off(core: &astarot_core::controller::Core) {
    let deadline = Instant::now() + TIMEOUT;
    while core.config().read(keys::ENABLE_TRANSLATION) {
        assert!(Instant::now() < deadline, "the stop turns translation off");
        std::thread::yield_now();
    }
}

#[test]
fn a_stop_inside_vr_settles_what_the_desktop_could_not_confirm() {
    let _lang = astarot_i18n::testing::use_language("en");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    let mut desk = Desk::new(&run);
    // Its answers no longer count.
    let other = core.clone();
    desk.stop_all(move || { other.revoke_delivery(); });
    desk.settle();
    assert!(desk.has(ng::sidebar::UNCONFIRMED));
    let vr = Panel::new(&run);
    vr.switch(ProjectAction::StopAll);
    vr.finish();
    desk.settle();
    assert!(!desk.has(ng::sidebar::UNCONFIRMED) && !desk.app().node_graph().has_stop_receipt());
    run.shutdown();
}

#[test]
fn a_start_inside_vr_takes_the_place_of_the_desktops_stop() {
    let _lang = astarot_i18n::testing::use_language("en");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    let saved = core.save_project(core.default_project().duplicate("Local workflow".into())).unwrap();
    core.config().write(keys::ENABLE_TRANSLATION, true).unwrap();
    let mut desk = Desk::new(&run);
    let (starts, start) = (Panel::new(&run), ProjectAction::Apply(Box::new(saved.clone())));
    let other = core.clone();
    desk.stop_all(move || {
        // While that still runs, a start asks first.
        translation_turns_off(&other);
        starts.switch(start);
        starts.finish();
    });
    desk.settle();
    assert_eq!(core.running_workflow(), Some(saved));
    let graph = desk.app().node_graph();
    assert!(!graph.stop_pending && !graph.has_stop_receipt() && !graph.has_pre_stop_snapshot());
    assert!(!desk.has(ng::sidebar::UNCONFIRMED) && !desk.has(ng::RESTORE_PREVIOUS));
    run.shutdown();
}

#[test]
fn a_stop_inside_vr_that_the_desktops_overtook_does_not_answer_it() {
    let _lang = astarot_i18n::testing::use_language("en");
    let run = TestRealtime::start();
    let core = run.realtime.backend().core();
    core.config().write(keys::ENABLE_TRANSLATION, true).unwrap();
    let mut desk = Desk::new(&run);
    let vr = Panel::new(&run);
    vr.switch(ProjectAction::StopAll);
    // Something is on again for the desktop to stop, once that one has turned all off.
    translation_turns_off(core);
    core.config().write(keys::ENABLE_TRANSLATION, true).unwrap();
    desk.frames(6);
    // Its own stop is no longer the last: it fails, while that of the desktop is under way.
    let ends = vr.clone();
    desk.stop_all(move || ends.finish());
    desk.settle();
    assert_eq!((core.running_workflow(), vr.1.borrow().stop_notice()), (None, None));
    assert!(!desk.has(ng::sidebar::UNCONFIRMED));
    assert!(desk.app().node_graph().has_stop_receipt() && desk.has(ng::RESTORE_PREVIOUS), "what the desktop stopped can come back");
    run.shutdown();
}
