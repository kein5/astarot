//! Confirm a particular job, even if the same model is downloaded again.
mod support;

use std::sync::Arc;
use std::time::Instant;

use astarot_i18n::keys::cpui::safeguard;
use astarot_platform::RecordingUrlOpener;
use astarot_ui::core_link::CoreLink;
use astarot_ui::model_downloads::{ModelDownloads, RowAction};
use cpui::{App, Key, Ui, accesskit::Role};
use segal_cpui::SegalTheme;
use serde_json::json;
use support::{Run, Stage};

struct Host {
    link: Arc<CoreLink>,
    list: ModelDownloads,
    pressed: RowAction,
}

impl Host {
    fn job(&mut self, job_id: &str) {
        self.list.set_for_test(
            &json!({"models":[{"id":"voice","name":"Voice","target":"tts","total_bytes":100,"license":"MIT"}]}),
            &json!({"jobs":{"voice":{"job_id":job_id,"phase":"downloading","action":"download"}}}),
        );
    }
}

impl App for Host {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.list.after_rows(
            ui,
            &SegalTheme::dark_studio(),
            None,
            Some(&self.link),
            &RecordingUrlOpener::default(),
            Instant::now(),
            std::mem::take(&mut self.pressed),
        );
    }
}

#[test]
fn only_confirming_the_same_job_sends_one_cancellation() {
    let _language = astarot_i18n::testing::use_language("en");
    let run = Run::start();
    run.ready();
    let mut host = Host { link: Arc::clone(&run.link), list: ModelDownloads::new(), pressed: RowAction::default() };
    host.job("one");
    let mut stage = Stage::new(host, SegalTheme::dark_studio().with_reduced_motion(true).to_cpui_theme(), 560., 400.);
    let count = || run.received().iter().filter(|e| e.as_str() == "/run/cancel_model_download").count();
    for attempt in 0..3 {
        stage.app.pressed.cancel = Some("voice".into());
        stage.frames(4);
        assert!(stage.says(&safeguard::CANCEL_SCOPE.to_string()));
        assert_eq!(stage.focused(), Some((Role::Button, safeguard::BACK.to_string())));
        assert_eq!(count(), 0);
        match attempt {
            0 => stage.key(Key::Escape),
            1 => {
                stage.app.job("two");
                stage.frames(2);
                assert!(!stage.says(&safeguard::CANCEL_SCOPE.to_string()));
            }
            _ => stage.click(Role::Button, &safeguard::STOP_DOWNLOAD.to_string()),
        }
        stage.frames(2);
    }
    assert_eq!(count(), 1);
    assert!(run.link.shutdown(support::TIMEOUT));
}
