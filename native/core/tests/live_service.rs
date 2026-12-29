//! Integration tests for `controller::live::LiveService` (ADR-029, PR 3).
//!
//! Covers default-off acceptance, startup-flag capping, idle switching vs `WorkflowBusy`,
//! UI `EditorDirty` conflicts, 3-field delete confirmation + separate UI/CLI undo slots,
//! reorder conflict detection, Stage 3 start-only + stop-race precedence + graph capability
//! traversal, output-only mute without side-effect cancellation, and guarded unmute (including
//! user-applied mute) with mandatory audit log and UI notice registration.

mod common;

use astarot_core::config::{Platform, keys};
use astarot_core::controller::Core;
use astarot_core::controller::live::{
    LiveAuditRecord, LiveAuditSink, LiveFeature, LiveFeatureStarter, LiveRequest, LiveResponse,
    LiveService, LiveStatus, LiveUiEvent, LiveUiSink, MuteOrigin, StartFeatureResponse,
    WorkflowWriteAction,
};
use astarot_core::controller::messages::plan::graph::{GraphOp, PlanError};
use common::fake_audio::FakeAudio;
use common::fake_voice::FakeVoice;
use common::{Setup, Ui};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

fn start_live(saved: Option<Value>) -> (Ui, LiveService, FakeVoice) {
    let voice = FakeVoice::new();
    let audio = FakeAudio::new();
    let mut setup = Setup {
        saved,
        platform: Platform::Linux,
        ..Setup::default()
    };
    setup.services.voice = voice.platform();
    setup.services.audio = audio.platform();
    setup.services.translation.weight_available = Arc::new(|_| true);
    let ui = Ui::with(setup);
    ui.ready();
    let svc = LiveService::new(Arc::clone(ui.backend.core()));
    (ui, svc, voice)
}

#[derive(Default)]
struct TestAuditSink {
    records: Mutex<Vec<LiveAuditRecord>>,
    fail_on_call: Mutex<Option<usize>>,
    calls: AtomicUsize,
}

impl TestAuditSink {
    fn fail_first() -> Arc<Self> {
        Arc::new(Self {
            records: Mutex::new(Vec::new()),
            fail_on_call: Mutex::new(Some(1)),
            calls: AtomicUsize::new(0),
        })
    }

    fn fail_second() -> Arc<Self> {
        Arc::new(Self {
            records: Mutex::new(Vec::new()),
            fail_on_call: Mutex::new(Some(2)),
            calls: AtomicUsize::new(0),
        })
    }
}

impl LiveAuditSink for TestAuditSink {
    fn write(&self, record: &LiveAuditRecord) -> Result<(), String> {
        let n = self.calls.fetch_add(1, Ordering::AcqRel) + 1;
        if *self.fail_on_call.lock().unwrap() == Some(n) {
            return Err(format!("simulated audit failure on call {n}"));
        }
        self.records.lock().unwrap().push(record.clone());
        Ok(())
    }
}

#[derive(Default)]
struct TestUiSink {
    events: Mutex<Vec<LiveUiEvent>>,
    fail_register: AtomicBool,
    fail_commit: AtomicBool,
    on_register: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl LiveUiSink for TestUiSink {
    fn notify(&self, event: LiveUiEvent) {
        self.events.lock().unwrap().push(event);
    }

    fn register_unmute_notice(&self, request_id: u64, previous_origin: MuteOrigin) -> Result<(), String> {
        if let Some(cb) = self.on_register.lock().unwrap().as_ref() {
            cb();
        }
        if self.fail_register.load(Ordering::Acquire) {
            return Err("simulated UI notice registration failure".into());
        }
        self.events.lock().unwrap().push(LiveUiEvent::VoiceUnmutePending {
            request_id,
            previous_origin,
        });
        Ok(())
    }

    fn commit_unmute_notice(&self, request_id: u64, previous_origin: MuteOrigin) -> Result<(), String> {
        if self.fail_commit.load(Ordering::Acquire) {
            return Err("simulated UI notice commit failure".into());
        }
        self.events.lock().unwrap().push(LiveUiEvent::VoiceUnmuteCommitted {
            request_id,
            previous_origin,
        });
        Ok(())
    }

    fn cancel_unmute_notice(&self, request_id: u64, reason: &str) {
        self.events.lock().unwrap().push(LiveUiEvent::VoiceUnmuteAborted {
            request_id,
            reason: reason.to_owned(),
        });
    }
}

#[test]
fn live_cli_is_disabled_by_default_and_startup_flag_respects_preapproved_cap_and_ui_disable() {
    let (_ui, svc, _voice) = start_live(Some(json!({
        "LIVE_CLI_ALLOW_WORKFLOW_WRITE": true,
        "LIVE_CLI_ALLOW_VOICE_MUTE": true
    })));
    let core = svc.core();

    // Default off: Stage 1 status is refused with LiveDisabled.
    assert_eq!(svc.handle(LiveRequest::Status), Err(PlanError::LiveDisabled));

    // `--enable-live-cli` enables acceptance for this launch ONLY, capped by pre-approved settings.
    core.live().enable_for_launch(core.config());
    assert!(!core.config().read(keys::LIVE_CLI_ENABLED), "must not write back to config");
    let status = svc.handle(LiveRequest::Status).unwrap().to_value();
    assert_eq!(status["capabilities"]["workflowWrite"], true);
    assert_eq!(status["capabilities"]["voiceMute"], true);
    assert_eq!(status["capabilities"]["workflowSwitch"], false);
    assert_eq!(status["capabilities"]["voiceUnmute"], false);

    // Even if another toggle is turned on later in config while still under startup-flag mode,
    // the startup cap holds (intersection of pre-approved at launch and current config).
    core.config().write(keys::LIVE_CLI_ALLOW_WORKFLOW_SWITCH, true).unwrap();
    let status = svc.handle(LiveRequest::Status).unwrap().to_value();
    assert_eq!(status["capabilities"]["workflowSwitch"], false);

    // Revoking a pre-approved capability takes effect immediately and advances capabilityGeneration.
    let gen_before = status["capabilityGeneration"].as_u64().unwrap();
    core.config().write(keys::LIVE_CLI_ALLOW_WORKFLOW_WRITE, false).unwrap();
    let status_after = svc.handle(LiveRequest::Status).unwrap().to_value();
    assert_eq!(status_after["capabilities"]["workflowWrite"], false);
    assert!(status_after["capabilityGeneration"].as_u64().unwrap() > gen_before);
    assert!(matches!(
        svc.handle(LiveRequest::SavePlan {
            id: 0,
            name: "Denied".into(),
            expected_rev: None,
            dry_run: false,
        }),
        Err(PlanError::CapabilityDenied(_))
    ));

    // Disabling live CLI in UI immediately overrides `--enable-live-cli`.
    core.live().disable_from_ui(core.config());
    assert_eq!(svc.handle(LiveRequest::Status), Err(PlanError::LiveDisabled));
}

#[test]
fn idle_standby_switch_succeeds_while_busy_and_dirty_editor_are_refused() {
    let (ui, svc, _voice) = start_live(Some(json!({
        "LIVE_CLI_ENABLED": true,
        "LIVE_CLI_ALLOW_WORKFLOW_WRITE": true,
        "LIVE_CLI_ALLOW_WORKFLOW_SWITCH": true
    })));
    let core = svc.core();

    // Create two workflows via live Stage 2.
    let LiveResponse::WorkflowWrite(w1) = svc
        .handle(LiveRequest::SavePlan {
            id: 0,
            name: "First".into(),
            expected_rev: None,
            dry_run: false,
        })
        .unwrap()
    else {
        panic!("expected WorkflowWrite");
    };
    assert_eq!(w1.action, WorkflowWriteAction::Saved);
    assert!(!w1.dry_run);
    let id1 = w1.document.project_id;
    let LiveResponse::WorkflowWrite(w2) = svc
        .handle(LiveRequest::SavePlan {
            id: 0,
            name: "Second".into(),
            expected_rev: None,
            dry_run: false,
        })
        .unwrap()
    else {
        panic!("expected WorkflowWrite");
    };
    let id2 = w2.document.project_id;

    // Apply workflow 1 while completely idle -> succeeds (sets lifecycle.running = true).
    let LiveResponse::ApplyWorkflow(applied1) = svc
        .handle(LiveRequest::ApplyWorkflow {
            id: id1,
            expected_rev: Some(1),
        })
        .unwrap()
    else {
        panic!("expected ApplyWorkflow");
    };
    assert!(applied1.applied);
    assert_eq!(core.active_project().unwrap().id, id1);

    // D4: `lifecycle.running == true` with all features off is still idle -> switching to 2 succeeds!
    let LiveResponse::ApplyWorkflow(applied2) = svc
        .handle(LiveRequest::ApplyWorkflow {
            id: id2,
            expected_rev: Some(1),
        })
        .unwrap()
    else {
        panic!("expected ApplyWorkflow");
    };
    assert_eq!(applied2.id, id2);
    assert_eq!(core.active_project().unwrap().id, id2);

    // D5: Unsaved edits on workflow 1 in UI reject switching to 1 with EditorDirty (exit 4).
    core.live().update_editor_state(Some(id1), true);
    assert_eq!(
        svc.handle(LiveRequest::ApplyWorkflow {
            id: id1,
            expected_rev: Some(1),
        }),
        Err(PlanError::EditorDirty)
    );

    // D4 + D7-2: With a feature running (translation enabled), switching is refused with WorkflowBusy (exit 5),
    // takes precedence over EditorDirty, and does NOT stop the running feature!
    core.config().write(keys::ENABLE_TRANSLATION, true).unwrap();
    let busy = svc
        .handle(LiveRequest::ApplyWorkflow {
            id: id1,
            expected_rev: Some(1),
        })
        .unwrap_err();
    assert!(
        matches!(busy, PlanError::WorkflowBusy(ref reasons) if reasons.iter().any(|r| r == "translation")),
        "{busy:?}"
    );
    assert!(core.active_features()[0], "live switch refusal must never stop running features");
    assert_eq!(core.active_project().unwrap().id, id2);

    // User stops translation; clearing dirty lets switch proceed.
    core.config().write(keys::ENABLE_TRANSLATION, false).unwrap();
    let _ = ui;
    core.live().update_editor_state(Some(id1), false);
    assert_eq!(
        svc.handle(LiveRequest::ApplyWorkflow {
            id: id1,
            expected_rev: Some(1),
        })
        .unwrap()
        .to_value()["id"],
        id1
    );
}

#[test]
fn delete_requires_exact_confirmation_and_keeps_ui_and_cli_undo_slots_separate() {
    let (_ui, svc, _voice) = start_live(Some(json!({
        "LIVE_CLI_ENABLED": true,
        "LIVE_CLI_ALLOW_WORKFLOW_WRITE": true
    })));
    let core = svc.core();

    let id_ui = svc
        .handle(LiveRequest::SavePlan {
            id: 0,
            name: "UI Target".into(),
            expected_rev: None,
            dry_run: false,
        })
        .unwrap()
        .to_value()["document"]["projectId"]
        .as_u64()
        .unwrap();
    let id_cli = svc
        .handle(LiveRequest::SavePlan {
            id: 0,
            name: "CLI Target".into(),
            expected_rev: None,
            dry_run: false,
        })
        .unwrap()
        .to_value()["document"]["projectId"]
        .as_u64()
        .unwrap();
    let id_extra = svc
        .handle(LiveRequest::SavePlan {
            id: 0,
            name: "Extra".into(),
            expected_rev: None,
            dry_run: false,
        })
        .unwrap()
        .to_value()["document"]["projectId"]
        .as_u64()
        .unwrap();

    // Exact match required: trailing space or case difference fails with RevisionConflict (4).
    assert_eq!(
        svc.handle(LiveRequest::DeleteWorkflow {
            id: id_cli,
            expected_rev: 1,
            confirm_name: "cli target".into(),
            dry_run: false,
        }),
        Err(PlanError::RevisionConflict)
    );
    assert_eq!(
        svc.handle(LiveRequest::DeleteWorkflow {
            id: id_cli,
            expected_rev: 1,
            confirm_name: "CLI Target ".into(),
            dry_run: false,
        }),
        Err(PlanError::RevisionConflict)
    );

    // Dirty editor rejects deletion with EditorDirty (4).
    core.live().update_editor_state(Some(id_cli), true);
    assert_eq!(
        svc.handle(LiveRequest::DeleteWorkflow {
            id: id_cli,
            expected_rev: 1,
            confirm_name: "CLI Target".into(),
            dry_run: false,
        }),
        Err(PlanError::EditorDirty)
    );
    core.live().update_editor_state(Some(id_cli), false);

    // Dry-run previews without deleting.
    let LiveResponse::DeleteWorkflow(preview) = svc
        .handle(LiveRequest::DeleteWorkflow {
            id: id_cli,
            expected_rev: 1,
            confirm_name: "CLI Target".into(),
            dry_run: true,
        })
        .unwrap()
    else {
        panic!("expected DeleteWorkflow");
    };
    assert!(preview.dry_run);
    assert!(!preview.deleted);
    assert!(preview.undo_token.is_none());
    assert_eq!(preview.id, id_cli);
    assert!(core.saved_projects().iter().any(|p| p.id == id_cli));

    // User deletes `id_ui` from the UI sidebar first.
    let ui_proj = core
        .saved_projects()
        .into_iter()
        .find(|p| p.id == id_ui)
        .unwrap();
    core.delete_workflow(&ui_proj).unwrap();

    // Immediately after, CLI deletes `id_cli`. This MUST NOT overwrite the UI undo slot!
    let LiveResponse::DeleteWorkflow(deleted) = svc
        .handle(LiveRequest::DeleteWorkflow {
            id: id_cli,
            expected_rev: 1,
            confirm_name: "CLI Target".into(),
            dry_run: false,
        })
        .unwrap()
    else {
        panic!("expected DeleteWorkflow");
    };
    assert!(!deleted.dry_run);
    assert!(deleted.deleted);
    let token = deleted.undo_token.expect("undo token");
    assert!(!core.saved_projects().iter().any(|p| p.id == id_cli));

    // UI undo still restores `id_ui` intact!
    let restored_ui = core.undo_delete_workflow().unwrap();
    assert_eq!(restored_ui.id, id_ui);
    assert_eq!(restored_ui.name, "UI Target");

    // Wrong token fails CLI undo; right token restores `id_cli` without applying it.
    assert_eq!(
        svc.handle(LiveRequest::UndoDeleteWorkflow {
            token: "wrong-token".into(),
        }),
        Err(PlanError::RevisionConflict)
    );
    let LiveResponse::UndoDeleteWorkflow(restored_cli) = svc
        .handle(LiveRequest::UndoDeleteWorkflow { token: token.clone() })
        .unwrap()
    else {
        panic!("expected UndoDeleteWorkflow");
    };
    assert_eq!(restored_cli.id, id_cli);
    assert_eq!(core.active_project(), None);

    // Slot is now empty -> second undo returns NotFound.
    assert_eq!(
        svc.handle(LiveRequest::UndoDeleteWorkflow { token }),
        Err(PlanError::NotFound)
    );

    // Reorder checks `--expected-order` strictly.
    let current: Vec<u64> = core.saved_projects().iter().map(|p| p.id).collect();
    let mut wrong_expected = current.clone();
    wrong_expected.reverse();
    assert_eq!(
        svc.handle(LiveRequest::ReorderWorkflows {
            ids: vec![id_extra, id_cli, id_ui],
            expected_order: wrong_expected,
        }),
        Err(PlanError::RevisionConflict)
    );
    let LiveResponse::ReorderWorkflows(reordered) = svc
        .handle(LiveRequest::ReorderWorkflows {
            ids: vec![id_extra, id_cli, id_ui],
            expected_order: current,
        })
        .unwrap()
    else {
        panic!("expected ReorderWorkflows");
    };
    assert_eq!(reordered.order, vec![id_extra, id_cli, id_ui]);
    assert_eq!(
        core.saved_projects().iter().map(|p| p.id).collect::<Vec<_>>(),
        vec![id_extra, id_cli, id_ui]
    );
}

#[test]
fn stage3_start_checks_graph_capabilities_and_user_stop_wins_race() {
    let (_ui, svc, _voice) = start_live(Some(json!({
        "LIVE_CLI_ENABLED": true,
        "LIVE_CLI_ALLOW_START_PASSIVE": true,
        "LIVE_CLI_ALLOW_START_VOICE_OUT": true
    })));
    let core = svc.core();

    // Starting RVC on default workflow (mic-driven) requires BOTH startVoiceOut AND startMic.
    let err = svc
        .handle(LiveRequest::StartFeature {
            feature: LiveFeature::Rvc,
        })
        .unwrap_err();
    assert_eq!(err, PlanError::CapabilityDenied("startMic".into()));

    // Inject a fake starter that simulates a user stop occurring mid-start: user stop must win!
    struct RacingStopStarter;
    impl LiveFeatureStarter for RacingStopStarter {
        fn start(&self, core: &Core, _feature: LiveFeature) -> Result<(), PlanError> {
            // Simulate user pressing Stop All while start is in flight.
            core.revoke_delivery();
            Ok(())
        }
    }
    core.live().set_feature_starter(Arc::new(RacingStopStarter));
    let race = svc
        .handle(LiveRequest::StartFeature {
            feature: LiveFeature::Translation,
        })
        .unwrap_err();
    assert!(
        matches!(race, PlanError::WorkflowBusy(ref r) if r.iter().any(|x| x == "user_stopped")),
        "{race:?}"
    );

    // Clean start succeeds with uniform D2 `{feature, active, changed}` shape and emits UI notice.
    struct OkStarter;
    impl LiveFeatureStarter for OkStarter {
        fn start(&self, core: &Core, feature: LiveFeature) -> Result<(), PlanError> {
            if feature == LiveFeature::Translation {
                let _ = core.config().write(keys::ENABLE_TRANSLATION, true);
            }
            Ok(())
        }
    }
    let ui_sink = Arc::new(TestUiSink::default());
    core.live().set_ui_sink(ui_sink.clone());
    core.live().set_feature_starter(Arc::new(OkStarter));
    let LiveResponse::StartFeature(StartFeatureResponse {
        feature,
        active,
        changed,
    }) = svc
        .handle(LiveRequest::StartFeature {
            feature: LiveFeature::Translation,
        })
        .unwrap()
    else {
        panic!("expected StartFeature");
    };
    assert_eq!(feature, LiveFeature::Translation);
    assert!(active);
    assert!(changed);
    // Calling start again while already active returns `{feature, active: true, changed: false}`.
    let LiveResponse::StartFeature(already) = svc
        .handle(LiveRequest::StartFeature {
            feature: LiveFeature::Translation,
        })
        .unwrap()
    else {
        panic!("expected StartFeature");
    };
    assert_eq!(
        already,
        StartFeatureResponse {
            feature: LiveFeature::Translation,
            active: true,
            changed: false,
        }
    );
    assert!(
        ui_sink
            .events
            .lock()
            .unwrap()
            .contains(&LiveUiEvent::FeatureStarted {
                feature: LiveFeature::Translation
            })
    );
}

#[test]
fn voice_unmute_handles_user_mute_stale_observation_audit_and_notice_failures() {
    let (ui, svc, _voice) = start_live(Some(json!({
        "LIVE_CLI_ENABLED": true,
        "LIVE_CLI_ALLOW_VOICE_MUTE": true,
        "LIVE_CLI_ALLOW_VOICE_UNMUTE": true
    })));
    let core = svc.core();
    let audit = Arc::new(TestAuditSink::default());
    let ui_sink = Arc::new(TestUiSink::default());
    core.live().set_audit_sink(audit.clone());
    core.live().set_ui_sink(ui_sink.clone());

    let status_of = || -> LiveStatus {
        let LiveResponse::Status(s) = svc.handle(LiveRequest::Status).unwrap() else {
            panic!("expected Status");
        };
        s
    };

    let wait_route_settled = || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let s = status_of();
            let route = s.voice.route.as_ref().expect("voice route snapshot");
            if !route.closed && !route.preparing && !route.pending && route.error.is_none() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "voice route stayed transitioning: {route:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    wait_route_settled();

    // User mutes output via UI/hotkey endpoint, then wait for VoiceRoute worker to confirm mute.
    let _ = ui.ok("/run/mute_voice", None);
    wait_route_settled();
    let status = status_of();
    assert!(status.voice.muted);
    assert_eq!(status.voice.mute_origin, MuteOrigin::User);
    let token_user = status.voice.observation_token;

    // Repeated CLI mute keeps `user` as original mute origin while advancing observation generation!
    let LiveResponse::MuteVoice(mute_again) = svc.handle(LiveRequest::MuteVoice).unwrap() else {
        panic!("expected MuteVoice");
    };
    wait_route_settled();
    assert!(!mute_again.changed);
    assert_eq!(mute_again.mute_origin, MuteOrigin::User);
    let token_after_remute = mute_again.observation_token;
    assert_ne!(token_user, token_after_remute);

    // Stale token from before re-mute is rejected with RevisionConflict (exit 4), output stays muted.
    assert_eq!(
        svc.handle(LiveRequest::UnmuteVoice {
            expected_observation: token_user,
        }),
        Err(PlanError::RevisionConflict)
    );
    assert!(status_of().voice.muted);

    // Audit failure before unmute keeps output muted and returns Io (exit 6).
    let failing_audit = TestAuditSink::fail_first();
    core.live().set_audit_sink(failing_audit);
    assert_eq!(
        svc.handle(LiveRequest::UnmuteVoice {
            expected_observation: token_after_remute.clone(),
        }),
        Err(PlanError::Io)
    );
    assert!(status_of().voice.muted);

    // UI notice registration failure before unmute also keeps output muted and returns Io (exit 6).
    core.live().set_audit_sink(audit.clone());
    ui_sink.fail_register.store(true, Ordering::Release);
    assert_eq!(
        svc.handle(LiveRequest::UnmuteVoice {
            expected_observation: token_after_remute.clone(),
        }),
        Err(PlanError::Io)
    );
    assert!(status_of().voice.muted);
    ui_sink.fail_register.store(false, Ordering::Release);

    // Re-mute occurring DURING UI notice registration causes pre-commit recheck to refuse (exit 4).
    let core_for_cb = Arc::clone(core);
    *ui_sink.on_register.lock().unwrap() = Some(Box::new(move || {
        core_for_cb
            .live()
            .record_mute_origin(MuteOrigin::User, String::new(), true);
    }));
    assert_eq!(
        svc.handle(LiveRequest::UnmuteVoice {
            expected_observation: token_after_remute,
        }),
        Err(PlanError::RevisionConflict)
    );
    assert!(status_of().voice.muted);
    *ui_sink.on_register.lock().unwrap() = None;

    // Fresh observation token succeeds in unmuting user-applied mute, with audit record + UI notice.
    let fresh_token = status_of().voice.observation_token;
    let LiveResponse::UnmuteVoice(res) = svc
        .handle(LiveRequest::UnmuteVoice {
            expected_observation: fresh_token,
        })
        .unwrap()
    else {
        panic!("expected UnmuteVoice");
    };
    assert!(res.unmuted);
    assert!(res.committed);
    assert!(res.changed);
    assert!(res.request_id.is_some());
    assert!(res.recording_errors.is_empty());
    assert_eq!(res.previous_mute_origin, MuteOrigin::User);
    wait_route_settled();
    assert!(!status_of().voice.muted);
    assert!(
        audit
            .records
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.phase == "committed" && r.outcome == "unmuted" && r.previous_mute_origin == MuteOrigin::User)
    );

    // Post-commit audit & notice failure reports committed unmute + recordingErrors and queues notice recovery.
    let _ = svc.handle(LiveRequest::MuteVoice).unwrap();
    wait_route_settled();
    let tok = status_of().voice.observation_token;
    core.live().set_audit_sink(TestAuditSink::fail_second());
    ui_sink.fail_commit.store(true, Ordering::Release);
    let LiveResponse::UnmuteVoice(post_err) = svc
        .handle(LiveRequest::UnmuteVoice {
            expected_observation: tok,
        })
        .unwrap()
    else {
        panic!("expected UnmuteVoice");
    };
    assert!(post_err.committed);
    assert!(post_err.unmuted);
    assert!(post_err.changed);
    assert_eq!(post_err.recording_errors.len(), 2);
    assert!(!core.live().pending_notice_recoveries().is_empty());
}

#[test]
fn noop_ui_sink_refuses_unmute_and_switch_does_not_deadlock_with_tts_mode_set() {
    let (_ui, svc, _voice) = start_live(Some(json!({
        "LIVE_CLI_ENABLED": true,
        "LIVE_CLI_ALLOW_WORKFLOW_WRITE": true,
        "LIVE_CLI_ALLOW_WORKFLOW_SWITCH": true,
        "LIVE_CLI_ALLOW_VOICE_MUTE": true,
        "LIVE_CLI_ALLOW_VOICE_UNMUTE": true,
        "SELECTED_TAB_NO": "2"
    })));
    let core = svc.core();
    let audit = Arc::new(TestAuditSink::default());
    core.live().set_audit_sink(audit);

    // Without a real UI sink installed, NoopUiSink must refuse unmute notice registration (Io)
    // and keep output muted.
    let LiveResponse::MuteVoice(muted) = svc.handle(LiveRequest::MuteVoice).unwrap() else {
        panic!("expected MuteVoice");
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        let LiveResponse::Status(s) = svc.handle(LiveRequest::Status).unwrap() else {
            panic!("expected Status");
        };
        let r = s.voice.route.as_ref().expect("voice route snapshot");
        if !r.pending && !r.preparing {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let obs = muted.observation_token;
    assert_eq!(
        svc.handle(LiveRequest::UnmuteVoice {
            expected_observation: obs,
        }),
        Err(PlanError::Io)
    );
    let LiveResponse::Status(after_fail) = svc.handle(LiveRequest::Status).unwrap() else {
        panic!("expected Status");
    };
    assert!(after_fail.voice.muted);

    // In-memory SavePlan(0) and ExportPreset(0) reflect current in-memory SELECTED_TAB_NO ("2").
    let LiveResponse::WorkflowWrite(saved) = svc
        .handle(LiveRequest::SavePlan {
            id: 0,
            name: "FromMem".into(),
            expected_rev: None,
            dry_run: false,
        })
        .unwrap()
    else {
        panic!("expected WorkflowWrite");
    };
    assert_eq!(saved.action, WorkflowWriteAction::Saved);
    assert_eq!(saved.document.tab, "2");
    let LiveResponse::Preset(exported) = svc
        .handle(LiveRequest::ExportPreset {
            id: 0,
            expected_rev: None,
        })
        .unwrap()
    else {
        panic!("expected Preset");
    };
    assert_eq!(exported.tab, "2");

    // Configure a non-off TTS mode so `active_features()` would acquire `selected.read()`;
    // `activate_workflow_if_idle` must use `active_features_without_selected()` and not deadlock.
    let mut voice_cfg = core.config().get("VOICE_SETTINGS");
    voice_cfg["mode"] = json!("chat");
    let _ = core.config().write_json(keys::VOICE_SETTINGS, voice_cfg);
    let id = saved.document.project_id;
    let LiveResponse::ApplyWorkflow(applied) = svc
        .handle(LiveRequest::ApplyWorkflow {
            id,
            expected_rev: None,
        })
        .unwrap()
    else {
        panic!("expected ApplyWorkflow");
    };
    assert!(applied.applied);
    assert_eq!(applied.id, id);
}

#[test]
fn live_mutate_graph_shares_schema3_engine_and_rejects_consent_forgery() {
    let (_ui, svc, _voice) = start_live(Some(json!({
        "LIVE_CLI_ENABLED": true,
        "LIVE_CLI_ALLOW_WORKFLOW_WRITE": true
    })));
    let LiveResponse::WorkflowWrite(created) = svc
        .handle(LiveRequest::SavePlan {
            id: 0,
            name: "LiveEdit".into(),
            expected_rev: None,
            dry_run: false,
        })
        .unwrap()
    else {
        panic!("expected WorkflowWrite");
    };
    let id = created.document.project_id;

    // Valid Schema 3 edit via live service.
    let LiveResponse::WorkflowWrite(edited) = svc
        .handle(LiveRequest::MutateGraph {
            id,
            ops: vec![GraphOp::AddNode {
                kind: "core.glossary".into(),
                xy: Some([520, 140]),
                name: Some("Live Glossary".into()),
                alias: None,
            }],
            expected_rev: Some(1),
            dry_run: false,
        })
        .unwrap()
    else {
        panic!("expected WorkflowWrite");
    };
    assert_eq!(edited.action, WorkflowWriteAction::Mutated);
    assert_eq!(edited.document.revision, 2);
    assert_eq!(edited.outcomes.len(), 1);

    // Attempting to enable unconsented chatbox fails with ConsentRequired.
    assert!(matches!(
        svc.handle(LiveRequest::MutateGraph {
            id,
            ops: vec![GraphOp::SetNodeEnabled {
                id: "out.chatbox".into(),
                enabled: true,
            }],
            expected_rev: Some(2),
            dry_run: false,
        }),
        Err(PlanError::ConsentRequired(_))
    ));
}

#[test]
fn dispatcher_feature_starter_uses_typed_commands_and_respects_wait_gate() {
    use astarot_core::controller::live::DispatcherFeatureStarter;
    use astarot_core::dispatch::{CommandHooks, CoreCommand, Dispatcher, Output, Routes};
    use astarot_core::protocol::Reply;

    struct NullOut;
    impl Output for NullOut {
        fn answer(&self, _: u16, _: Option<&str>, _: &Value) {}
        fn received(&self, _: &str, _: &Value) {}
        fn note(&self, _: &str) {}
    }

    let (_ui, svc, _voice) = start_live(Some(json!({
        "LIVE_CLI_ENABLED": true,
        "LIVE_CLI_ALLOW_START_TRANSLATION": true,
    })));
    let core = svc.core();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_handle = Arc::clone(&seen);
    let core_handle = Arc::clone(core);
    let hooks = CommandHooks {
        handle: Arc::new(move |cmd| {
            seen_handle.lock().unwrap().push(cmd.endpoint().to_owned());
            match cmd {
                CoreCommand::EnableTranslation => {
                    let _ = core_handle.config().write(keys::ENABLE_TRANSLATION, true);
                    Reply::ok(json!(true))
                }
                _ => core_handle.execute_command(cmd),
            }
        }),
        stamp: None,
        publish: None,
    };
    let dispatcher = Dispatcher::with_commands(Routes::new(), Arc::new(NullOut), None, Some(hooks));
    let starter = DispatcherFeatureStarter::new(Arc::downgrade(&dispatcher));

    // Before startup finishes, WAIT commands return 423 -> PlanError::WorkflowBusy without running.
    let before_open = starter.start(core, LiveFeature::Translation).unwrap_err();
    assert!(matches!(before_open, PlanError::WorkflowBusy(_)), "{before_open:?}");
    assert!(seen.lock().unwrap().is_empty());

    // After startup finishes, the typed CoreCommand runs without relying on legacy Routes.
    dispatcher.open();
    starter.start(core, LiveFeature::Translation).unwrap();
    assert_eq!(*seen.lock().unwrap(), vec!["/set/enable/translation"]);
}
