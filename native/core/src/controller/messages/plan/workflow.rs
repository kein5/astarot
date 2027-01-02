//! Workflow operations shared by the graph, library and keyboard.
use super::{Core, Project};
use crate::config::{self, keys, project_file};
use serde_json::{Value, json};
use std::time::Instant;
use std::{
    io::{self, ErrorKind},
    path::Path,
};

const DELETED_DEFAULTS: &str = "workflow-deleted-defaults.json";
const ORDER: &str = "workflow-order.json";

const RESERVED: &str = "workflow-reserved.json";

fn write_file(path: &Path, expected: Option<&Value>, value: &Value) -> io::Result<()> {
    config::retry_held_open(path, || config::write_project(path, expected, value))
}

fn read_ids(path: &Path) -> io::Result<(Option<Value>, Vec<u64>)> {
    let data = match project_file::read(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok((None, vec![])),
        other => other?,
    };
    if data["schema"] != 1 {
        return Err(ErrorKind::InvalidData.into());
    }
    let ids: Vec<u64> = serde_json::from_value(data["ids"].clone())?;
    Ok((Some(data), ids))
}

// A damaged or missing display order must not make a deleted id available again.
// Never overwrite an unreadable file or assume unknown reservations are empty.
fn order(dir: &Path) -> io::Result<(Option<Value>, Vec<u64>)> {
    match read_ids(&dir.join(ORDER)) {
        Ok((Some(data), ids)) => Ok((Some(data), ids)),
        missing => match read_ids(&dir.join(RESERVED))? {
            (Some(_), ids) => Ok((None, ids)),
            _ => missing,
        },
    }
}

pub(super) fn highest(dir: &Path) -> io::Result<u64> {
    Ok(order(dir)?.1.into_iter().max().unwrap_or(0))
}

pub(super) fn reserved(core: &Core) -> io::Result<u64> {
    highest(&core.config().environment().state_dir)
}

pub(super) fn sort(core: &Core, projects: &mut [Project]) {
    let (_, ids) = order(&core.config().environment().state_dir).unwrap_or_default();
    let rank: std::collections::HashMap<_, _> =
        ids.into_iter().enumerate().map(|(i, id)| (id, i)).collect();
    projects.sort_by_key(|p| (rank.get(&p.id).copied().unwrap_or(usize::MAX), p.id));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarChange {
    Manual(bool),
    Automatic,
}

impl Core {
    pub fn set_sidebar_collapsed(&self, change: SidebarChange) -> Result<(), config::Invalid> {
        if let SidebarChange::Manual(value) = change {
            self.config()
                .write(keys::WORKFLOW_SIDEBAR_COLLAPSED, value)?;
        }
        Ok(())
    }

    /// `width` is in logical pixels at a UI size of 100%, or 0 for the one the app picks.
    pub fn set_sidebar_width(&self, width: i64) -> Result<(), config::Invalid> {
        self.config().write(keys::WORKFLOW_SIDEBAR_WIDTH, width)?;
        Ok(())
    }

    pub fn set_setup_card_dismissed(&self, dismissed: bool) -> Result<(), config::Invalid> {
        self.config()
            .write(keys::WORKFLOW_CARD_DISMISSED, dismissed)?;
        Ok(())
    }

    /// The default is pinned. Keep the undo slot even when other rows move.
    pub fn reorder_workflows(&self, ids: &[u64]) -> io::Result<()> {
        let _guard = self.delivery.deleted.lock().unwrap();
        self.store_order(ids)
    }

    fn store_order(&self, ids: &[u64]) -> io::Result<()> {
        let dir = &self.config().environment().state_dir;
        let (before, old) = order(dir)?;
        let mut expected: Vec<_> = self.saved_projects().iter().map(|p| p.id).collect();
        let mut sorted = ids.to_vec();
        sorted.sort_unstable();
        expected.sort_unstable();
        if sorted != expected {
            return Err(ErrorKind::InvalidInput.into());
        }
        let mut live = ids.iter().copied();
        let mut next = Vec::new();
        for id in old {
            if expected.binary_search(&id).is_err() {
                next.push(id);
            } else if let Some(id) = live.next() {
                next.push(id);
            }
        }
        next.extend(live);
        let value = json!({"schema":1, "ids":next});
        if config::to_python_json(&value).len() as u64 > project_file::LIMIT {
            return Err(ErrorKind::FileTooLarge.into());
        }
        let backup = dir.join(RESERVED);
        let (previous, _) = read_ids(&backup)?;
        write_file(&dir.join(ORDER), before.as_ref(), &value)?;
        // No deletion is allowed until both copies reserve the number.
        write_file(&backup, previous.as_ref(), &value)
    }

    /// Built-in IDs are independent of saved file IDs and display order.
    pub fn default_workflow_deleted(&self, id: u64) -> bool {
        let path = self.config().environment().state_dir.join(DELETED_DEFAULTS);
        read_ids(&path).is_ok_and(|(_, ids)| ids.contains(&id))
    }

    /// Keep one original document in memory. The retained order entry also reserves its id.
    pub fn delete_workflow(&self, project: &Project) -> io::Result<()> {
        let mut deleted = self.delivery.deleted.lock().unwrap();
        if project.id == 0 {
            // The settings still supply the startup route. Only the list entry goes away.
            if *project != self.default_project() {
                return Err(ErrorKind::InvalidInput.into());
            }
            let path = self.config().environment().state_dir.join(DELETED_DEFAULTS);
            let (before, mut ids) = read_ids(&path)?;
            if ids.contains(&project.id) {
                return Err(ErrorKind::NotFound.into());
            }
            ids.push(project.id);
            let data = json!({"schema": 1, "ids": ids});
            config::retry_held_open(&path, || {
                if self.running_workflow().is_some_and(|p| p.id == 0) {
                    return Err(ErrorKind::InvalidInput.into());
                }
                config::write_project(&path, before.as_ref(), &data)
            })?;
            *deleted = Some((project.id, data));
            return Ok(());
        }
        if self.active_project().is_some_and(|p| p.id == project.id) {
            return Err(ErrorKind::InvalidInput.into());
        }
        let (current, data) = self
            .read_project_raw(project.id)
            .ok_or(ErrorKind::NotFound)?;
        if current != *project || !current.unresolved.is_empty() {
            return Err(ErrorKind::InvalidData.into());
        }
        let ids: Vec<_> = self.saved_projects().iter().map(|p| p.id).collect();
        self.store_order(&ids)?;
        let path = self.project_path(project.id);
        config::retry_held_open(&path, || {
            // The panel inside VR can start it between the tries.
            if self.active_project().is_some_and(|p| p.id == project.id) {
                return Err(ErrorKind::InvalidInput.into());
            }
            config::delete_project(&path, &data)
        })?;
        *deleted = Some((project.id, data));
        Ok(())
    }

    pub fn undo_delete_workflow(&self) -> io::Result<Project> {
        let mut deleted = self.delivery.deleted.lock().unwrap();
        let (id, data) = deleted.as_ref().ok_or(ErrorKind::NotFound)?;
        if *id == 0 {
            let path = self.config().environment().state_dir.join(DELETED_DEFAULTS);
            let mut ids: Vec<u64> = serde_json::from_value(data["ids"].clone())?;
            ids.retain(|other| other != id);
            write_file(&path, Some(data), &json!({"schema": 1, "ids": ids}))?;
            *deleted = None;
            return Ok(self.default_project());
        }
        let project = Project::decode(data).ok_or(ErrorKind::InvalidData)?;
        write_file(&self.project_path(*id), None, data)?;
        *deleted = None;
        Ok(project)
    }

    /// Live CLI deletion (D6, D10, D16):
    /// - Requires exact ID, revision, and name match (no trim/case-fold/normalization).
    /// - Refuses default (0), active/applied, running, UI-dirty, and unresolved workflows.
    /// - Keeps the CLI 1-slot undo completely separate from the UI's `self.delivery.deleted`.
    pub fn delete_workflow_from_cli(
        &self,
        id: u64,
        expected_rev: u64,
        confirm_name: &str,
        dry_run: bool,
    ) -> Result<crate::controller::live::protocol::DeleteWorkflowResponse, super::graph::PlanError> {
        use super::graph::PlanError::*;
        use crate::controller::live::protocol::{CliUndoRef, DeleteWorkflowResponse};
        if id == 0 {
            return Err(PolicyDenied);
        }
        let _order_guard = self.delivery.deleted.lock().unwrap();
        if self.active_project().is_some_and(|p| p.id == id)
            || self.running_workflow().is_some_and(|p| p.id == id && !self.live_busy_reasons().is_empty())
        {
            return Err(WorkflowBusy(vec!["active_workflow".into()]));
        }
        if self.live.editor_snapshot().is_dirty_or_unsynced_for(id) {
            return Err(EditorDirty);
        }
        let Some((current, data)) = self.read_project_raw(id) else {
            return Err(NotFound);
        };
        if !current.unresolved.is_empty() {
            return Err(UnresolvedNodes);
        }
        if current.revision != expected_rev || current.name != confirm_name {
            return Err(RevisionConflict);
        }

        let replaced_cli_undo = self
            .live
            .peek_cli_undo()
            .map(|(uid, uname)| CliUndoRef { id: uid, name: uname });
        if dry_run {
            return Ok(DeleteWorkflowResponse {
                dry_run: true,
                deleted: false,
                id: current.id,
                revision: current.revision,
                name: current.name,
                node_count: current.graph.nodes.len(),
                undo_token: None,
                replaced_cli_undo,
            });
        }

        let _workflow_op = self.lock_workflow_op();
        // Reserve ID in both workflow-order.json and workflow-reserved.json BEFORE deleting.
        let ids: Vec<_> = self.saved_projects().iter().map(|p| p.id).collect();
        self.store_order(&ids).map_err(super::graph::PlanError::from)?;

        let path = self.project_path(id);
        let mut dirty_refusal = false;
        let delete_res = config::retry_held_open(&path, || {
            let selected = self.delivery.selected.read().unwrap();
            let editor = self.live.editor_read_guard();
            if selected.as_ref().is_some_and(|p| p.id == id) {
                return Err(ErrorKind::ResourceBusy.into());
            }
            if editor.is_dirty_or_unsynced_for(id) {
                dirty_refusal = true;
                return Err(ErrorKind::AlreadyExists.into());
            }
            let Some((recheck, recheck_data)) = self.read_project_raw(id) else {
                return Err(ErrorKind::NotFound.into());
            };
            if recheck.revision != expected_rev
                || recheck.name != confirm_name
                || recheck_data != data
            {
                return Err(ErrorKind::AlreadyExists.into());
            }
            config::delete_project(&path, &data)
        });
        drop(_workflow_op);
        if let Err(err) = delete_res {
            return Err(match err.kind() {
                ErrorKind::ResourceBusy => WorkflowBusy(vec!["active_workflow".into()]),
                ErrorKind::NotFound => NotFound,
                ErrorKind::AlreadyExists => {
                    if dirty_refusal {
                        EditorDirty
                    } else {
                        RevisionConflict
                    }
                }
                _ => super::graph::PlanError::from(err),
            });
        }

        let token = self.live.store_cli_undo(id, current.name.clone(), data);
        Ok(DeleteWorkflowResponse {
            dry_run: false,
            deleted: true,
            id: current.id,
            revision: current.revision,
            name: current.name,
            node_count: current.graph.nodes.len(),
            undo_token: Some(token),
            replaced_cli_undo,
        })
    }

    /// Restores only the most recent CLI deletion matching `token` (D10).
    /// Never overwrites an existing workflow file and never touches the UI undo slot.
    pub fn undo_delete_workflow_from_cli(
        &self,
        token: &str,
    ) -> Result<Project, super::graph::PlanError> {
        use super::graph::PlanError::*;
        let _order_guard = self.delivery.deleted.lock().unwrap();
        let entry = self.live.match_cli_undo(token)?;
        let path = self.project_path(entry.id);
        if path.exists() {
            return Err(RevisionConflict);
        }
        let project = Project::decode(&entry.data)
            .ok_or_else(|| ValidationFailed(vec!["corrupt undo workflow payload".into()]))?;
        write_file(&path, None, &entry.data).map_err(super::graph::PlanError::from)?;
        self.live.clear_cli_undo_if_token(token);
        Ok(project)
    }

    /// Reorders saved workflows from CLI after verifying `--expected-order` (D6).
    pub fn reorder_workflows_from_cli(
        &self,
        ids: &[u64],
        expected_order: &[u64],
    ) -> Result<Vec<u64>, super::graph::PlanError> {
        use super::graph::PlanError::*;
        let _order_guard = self.delivery.deleted.lock().unwrap();
        let current_order: Vec<u64> = self.saved_projects().iter().map(|p| p.id).collect();
        if current_order != expected_order {
            return Err(RevisionConflict);
        }
        if ids.contains(&0) {
            return Err(ValidationFailed(vec![
                "default workflow (id 0) is pinned first and must not be included in reorder".into(),
            ]));
        }
        let mut sorted_req = ids.to_vec();
        let mut sorted_cur = current_order.clone();
        sorted_req.sort_unstable();
        sorted_cur.sort_unstable();
        if sorted_req != sorted_cur {
            return Err(ValidationFailed(vec![
                "reorder requires an exact permutation of all saved workflow IDs".into(),
            ]));
        }
        self.store_order(ids).map_err(super::graph::PlanError::from)?;
        Ok(ids.to_vec())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartChoice {
    SaveAndStart,
    UseSaved,
    Cancel,
}

/// Keep the exact projects the user saw, so a late confirmation cannot switch another row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartPrompt {
    pub stopping: Option<Project>,
    pub starting: Project,
    pub saved: Option<Project>,
    pub dirty: bool,
    epoch: u64,
}

#[derive(Debug)]
pub enum StartResult {
    Confirm(Box<StartPrompt>),
    Ready(Box<Project>),
    Cancelled,
}

impl Core {
    /// The applied plan remains available for recovery after a stop.
    pub fn running_workflow(&self) -> Option<Project> {
        let selected = self.delivery.selected.read().unwrap().clone();
        let running = self.delivery.lifecycle.lock().unwrap().running;
        let live = running
            || self.active_features().contains(&true)
            || self.talk_ai_active()
            || self.saving_files()
            || self.recording_phrase();
        live.then(|| selected.unwrap_or_else(|| self.default_project()))
    }

    pub fn workflow_differs(&self, editor: &Project) -> bool {
        self.running_workflow().is_some_and(|p| !p.is_run_of(editor))
    }

    pub fn start_workflow(
        &self,
        draft: Project,
        answer: Option<(&StartPrompt, StartChoice)>,
    ) -> io::Result<StartResult> {
        if matches!(answer, Some((_, StartChoice::Cancel))) {
            return Ok(StartResult::Cancelled);
        }
        let epoch = self.delivery_epoch();
        let saved = if draft.revision != 0 {
            Some(
                self.read_project(draft.id)
                    .filter(|p| p.revision == draft.revision)
                    .ok_or(ErrorKind::AlreadyExists)?,
            )
        } else if draft.id == 0 && draft.name.is_empty() {
            Some(self.default_project())
        } else {
            None
        };
        let dirty = saved.as_ref() != Some(&draft);
        let stopping = self.running_workflow();
        let prompt = StartPrompt {
            stopping,
            starting: draft,
            saved,
            dirty,
            epoch,
        };
        if let Some((before, _)) = answer
            && before != &prompt
        {
            return Err(ErrorKind::AlreadyExists.into());
        }
        if answer.is_none()
            && (dirty
                || prompt
                    .stopping
                    .as_ref()
                    .is_some_and(|p| p != &prompt.starting))
        {
            return Ok(StartResult::Confirm(Box::new(prompt)));
        }
        let candidate = if dirty && matches!(answer, Some((_, StartChoice::SaveAndStart))) {
            self.save_project(prompt.starting)?
        } else {
            prompt.saved.ok_or(ErrorKind::InvalidInput)?
        };
        if self.delivery_epoch() != epoch || !self.can_select_project(&candidate) {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(StartResult::Ready(Box::new(candidate)))
    }

    pub fn finish_workflow_stop(&self, epoch: u64) -> bool {
        let generation = {
            let state = self.delivery.lifecycle.lock().unwrap();
            if state.starting != 0 {
                return false;
            }
            state.generation
        };
        self.finish_stop_generation(epoch, generation)
    }

    fn finish_stop_generation(&self, epoch: u64, generation: u64) -> bool {
        if self.active_features().contains(&true)
            || self.talk_ai_active()
            || self.saving_files()
            || self.voice().is_some_and(|v| !v.workflow_voice_idle())
            || !self.file_status().finalizing.is_empty()
        {
            return false;
        }
        let mut state = self.delivery.lifecycle.lock().unwrap();
        if state.generation != generation || state.starting != 0 || !self.delivery.current(epoch) {
            return false;
        }
        state.generation = state.generation.wrapping_add(1);
        state.languages = None;
        state.running = false;
        true
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StopState {
    Stopped,
    StillRunning,
    #[default]
    Unconfirmed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StopReport {
    pub routes: StopState,
    pub downloads: StopState,
    pub speech_servers: StopState,
    pub translation: StopState,
    pub connections: StopState,
}

impl StopReport {
    pub fn complete(self) -> bool {
        [
            self.routes,
            self.downloads,
            self.speech_servers,
            self.translation,
            self.connections,
        ]
        .into_iter()
        .all(|s| s == StopState::Stopped)
    }
}

/// Snapshot the owners at the button press, before the worker can be delayed.
#[derive(Clone, Copy)]
pub struct StopTargets {
    epoch: u64,
    deadline: Option<Instant>,
    speech: u64,
    models: u64,
    fonts: u64,
    runtime: u64,
}

impl Core {
    /// `epoch` is that of the stop of the routes. Once something is started or stopped after it,
    /// these owners are no longer what was to stop, and they stay as they are.
    pub fn workflow_stop_targets(&self, epoch: u64, deadline: Option<Instant>) -> StopTargets {
        StopTargets {
            epoch,
            deadline,
            speech: self.speech_servers().hub().next_owner(),
            models: self.download_generation(),
            fonts: self.font_download_generation(),
            runtime: self.voice().map_or(0, |voice| voice.runtime_generation()),
        }
    }

    pub fn stop_workflow_resources(&self) -> StopReport {
        self.stop_workflow_targets(self.workflow_stop_targets(self.delivery_epoch(), None))
    }

    /// Runs off the UI thread. Check the same deadline as the receiving UI
    /// before each side effect and after waiting for a service's control lock.
    pub fn stop_workflow_targets(&self, targets: StopTargets) -> StopReport {
        use StopState::*;
        let current = || {
            self.delivery.current(targets.epoch)
                && targets
                    .deadline
                    .is_none_or(|deadline| Instant::now() < deadline)
        };
        if !current() {
            return StopReport::default();
        }
        let runtime = self
            .voice()
            .is_none_or(|voice| voice.stop_workflow_voice(self, targets.runtime, current));
        let downloads = current() && self.cancel_workflow_downloads(targets.models, targets.fonts, current);
        let speech = current() && self.speech_servers().stop_owned(targets.speech, current);
        if current() {
            self.stop_talk_proxy();
        }
        let connections = current() && self.disconnect_workflow_clients(&current);
        let translation = if current() {
            self.unload_workflow_translation(&current)
        } else {
            Unconfirmed
        };
        let mut report = StopReport {
            routes: Unconfirmed,
            downloads: if downloads && runtime {
                Stopped
            } else {
                Unconfirmed
            },
            translation,
            speech_servers: if speech { Stopped } else { Unconfirmed },
            connections: if connections { Stopped } else { Unconfirmed },
        };
        self.recheck_workflow_stop(targets, &mut report);
        report
    }

    /// A service may have restarted since its owner answered. Never promote
    /// an unconfirmed child exit to success based on an empty model slot.
    pub fn recheck_workflow_stop(&self, targets: StopTargets, report: &mut StopReport) {
        use StopState::*;
        // The owners confirmed completion under their locks. Every subsequent
        // start increments its generation before publishing work. A concurrent
        // status reader alone cannot invalidate that confirmation.
        if self.workflow_downloads_idle() == Some(false) {
            report.downloads = StillRunning;
        }
        if !self.speech_servers().owned_idle() {
            report.speech_servers = StillRunning;
        }
        match self.workflow_translation_idle() {
            Some(false) => report.translation = StillRunning,
            None => report.translation = Unconfirmed,
            Some(true) => {}
        }
        if !self.workflow_clients_idle() && report.connections == Stopped {
            report.connections = Unconfirmed;
        }
        // Cross-check the entire observation interval. A new owner could
        // otherwise arrive between checking its slot and confirming the stop.
        if report.downloads == Stopped
            && (self.download_generation() != targets.models
                || self.font_download_generation() != targets.fonts
                || self
                    .voice()
                    .is_some_and(|v| v.runtime_generation() != targets.runtime))
        {
            report.downloads = Unconfirmed;
        }
        if report.speech_servers == Stopped
            && self.speech_servers().hub().next_owner() != targets.speech
        {
            report.speech_servers = Unconfirmed;
        }
        if !self.delivery.current(targets.epoch)
            || targets.deadline.is_some_and(|d| Instant::now() >= d)
        {
            report.routes = Unconfirmed;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{free_graph::WorkflowTemplate, graph};
    use super::*;
    use crate::config::LanguageChoice;
    use crate::controller::{Services, test_support::core};
    use std::fs;

    fn save(c: &Core, name: &str) -> Project {
        c.save_project(c.default_project().duplicate(name.into()))
            .unwrap()
    }

    fn prompt(c: &Core, p: &Project) -> Box<StartPrompt> {
        let StartResult::Confirm(q) = c.start_workflow(p.clone(), None).unwrap() else {
            panic!()
        };
        q
    }

    #[test]
    fn switch_requires_the_current_pair_and_retains_the_editor() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let a = save(&c, "A");
        let b = save(&c, "B");
        let StartResult::Ready(first) = c.start_workflow(a.clone(), None).unwrap() else {
            panic!()
        };
        assert!(c.select_project(*first, c.revoke_delivery()));
        let q = prompt(&c, &b);
        assert_eq!(q.stopping, Some(a.clone()));
        assert_eq!(q.starting, b);
        assert!(!q.dirty);
        assert!(matches!(
            c.start_workflow(b.clone(), Some((&q, StartChoice::Cancel))),
            Ok(StartResult::Cancelled)
        ));
        assert_eq!(c.running_workflow(), Some(a));
        let mut draft = b.clone();
        draft.name = "Edited".into();
        assert!(
            c.start_workflow(draft.clone(), Some((&q, StartChoice::UseSaved)))
                .is_err()
        );
        let q = prompt(&c, &draft);
        assert!(q.dirty);
        let StartResult::Ready(plan) = c
            .start_workflow(draft.clone(), Some((&q, StartChoice::UseSaved)))
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(*plan, b);
        assert!(c.select_project(*plan, c.revoke_delivery()));
        assert!(c.workflow_differs(&draft));
        assert!(!c.workflow_differs(&b));
        assert!(
            c.start_workflow(draft.clone(), Some((&q, StartChoice::SaveAndStart)))
                .is_err()
        );
        let q = prompt(&c, &draft);
        let StartResult::Ready(plan) = c
            .start_workflow(draft, Some((&q, StartChoice::SaveAndStart)))
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(plan.revision, b.revision + 1);
        assert_eq!(plan.name, "Edited");
        assert!(c.select_project(*plan.clone(), c.revoke_delivery()));
        assert!(!c.workflow_differs(&plan));
        let draft = b.duplicate("New".into());
        let q = prompt(&c, &draft);
        assert!(q.saved.is_none());
        assert!(
            c.start_workflow(draft, Some((&q, StartChoice::UseSaved)))
                .is_err()
        );
    }

    #[test]
    fn deleting_the_default_survives_restart_and_leaves_new_defaults_visible() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let default = c.default_project();
        assert!(!c.default_workflow_deleted(0));
        c.delete_workflow(&default).unwrap();
        assert!(c.default_workflow_deleted(0));
        assert_eq!(c.undo_delete_workflow().unwrap(), default);
        assert!(!c.default_workflow_deleted(0));
        c.delete_workflow(&default).unwrap();
        let copy = save(&c, "copy");
        c.delete_workflow(&copy).unwrap();
        assert_eq!(c.undo_delete_workflow().unwrap(), copy);
        drop(c);

        let reopened = core(dir.path(), Services::default());
        assert!(reopened.default_workflow_deleted(0));
        let available: Vec<_> = [0, 1].into_iter()
            .filter(|&id| !reopened.default_workflow_deleted(id)).collect();
        assert_eq!(available, [1]);
        assert_eq!(reopened.saved_projects(), [copy]);
        assert!(reopened.undo_delete_workflow().is_err());
    }

    #[test]
    fn a_running_default_cannot_be_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let default = c.default_project();
        assert!(c.activate_workflow(default.clone(), c.revoke_delivery()));
        assert!(c.delete_workflow(&default).is_err());
        assert!(!c.default_workflow_deleted(0));
    }

    #[test]
    fn order_survives_rename_copy_delete_create_and_undo() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let a = save(&c, "A");
        let mut b = save(&c, "B");
        let copy = c.save_project(a.duplicate("Copy".into())).unwrap();
        let ids = || c.saved_projects().iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(ids(), [1, 2, 3]);
        assert!(c.reorder_workflows(&[1, 2, 2]).is_err());
        c.reorder_workflows(&[3, 1, 2]).unwrap();
        b.name = "Renamed".into();
        c.save_project(b).unwrap();
        assert_eq!(ids(), [3, 1, 2]);
        c.delete_workflow(&copy).unwrap();
        assert_eq!(save(&c, "New").id, 4);
        assert_eq!(ids(), [1, 2, 4]);
        assert_eq!(c.undo_delete_workflow().unwrap(), copy);
        assert_eq!(ids(), [3, 1, 2, 4]);
        assert!(c.undo_delete_workflow().is_err());
        c.delete_workflow(&a).unwrap();
        let other = core(dir.path(), Services::default());
        assert!(other.undo_delete_workflow().is_err());
        assert_eq!(
            other
                .saved_projects()
                .iter()
                .map(|p| p.id)
                .collect::<Vec<_>>(),
            [3, 2, 4]
        );
        fs::write(c.project_path(1), b"{}").unwrap();
        assert!(c.undo_delete_workflow().is_err());
        assert_eq!(fs::read(c.project_path(1)).unwrap(), b"{}");
    }

    #[test]
    fn earlier_deletions_stay_reserved_across_reorder_restart_and_damaged_order() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let a = save(&c, "A");
        let b = save(&c, "B");
        let d = save(&c, "C");
        c.delete_workflow(&d).unwrap();
        c.delete_workflow(&b).unwrap();
        c.reorder_workflows(&[a.id]).unwrap();
        assert_eq!(order(dir.path()).unwrap().1, [1, 2, 3]);
        assert_eq!(c.undo_delete_workflow().unwrap(), b);
        assert!(c.undo_delete_workflow().is_err());
        fs::write(dir.path().join(ORDER), b"{").unwrap();
        let reopened = core(dir.path(), Services::default());
        assert_eq!(save(&reopened, "New").id, 4);
        assert_eq!(highest(dir.path()).unwrap(), 3);
        assert_eq!(fs::read(dir.path().join(ORDER)).unwrap(), b"{");
    }

    #[test]
    fn old_settings_hide_the_card_and_only_manual_collapse_persists() {
        for old in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            if old {
                fs::write(dir.path().join("config.json"), r#"{"UI_LANGUAGE":"ja"}"#).unwrap();
            }
            let c = core(dir.path(), Services::default());
            assert_eq!(c.config().read(keys::WORKFLOW_CARD_DISMISSED), old);
            assert_eq!(
                c.config().read(keys::HOTKEYS).get("stop_all"),
                Some(&crate::config::HotkeyEntry::Unbound)
            );
            c.set_setup_card_dismissed(false).unwrap();
            c.config()
                .write(keys::FIRST_RUN_SETUP_PENDING, false)
                .unwrap();
            assert!(!c.config().read(keys::WORKFLOW_CARD_DISMISSED));
            c.set_setup_card_dismissed(true).unwrap();
            c.set_sidebar_collapsed(SidebarChange::Manual(true))
                .unwrap();
            c.set_sidebar_collapsed(SidebarChange::Automatic).unwrap();
            // The app picks the width until the user does.
            assert_eq!(c.config().read(keys::WORKFLOW_SIDEBAR_WIDTH), 0);
            c.set_sidebar_width(312).unwrap();
            assert!(c.set_sidebar_width(-1).is_err());
            c.config().save_now();
            let new = core(dir.path(), Services::default());
            assert!(new.config().read(keys::WORKFLOW_CARD_DISMISSED));
            assert!(new.config().read(keys::WORKFLOW_SIDEBAR_COLLAPSED));
            assert_eq!(new.config().read(keys::WORKFLOW_SIDEBAR_WIDTH), 312);
            new.set_sidebar_collapsed(SidebarChange::Manual(false))
                .unwrap();
            new.set_sidebar_collapsed(SidebarChange::Automatic).unwrap();
            assert!(!new.config().read(keys::WORKFLOW_SIDEBAR_COLLAPSED));
            new.set_setup_card_dismissed(false).unwrap();
            new.config().save_now();
            assert!(
                !core(dir.path(), Services::default())
                    .config()
                    .read(keys::WORKFLOW_CARD_DISMISSED)
            );
        }
    }

    #[test]
    fn edited_files_cli_and_switch_require_current_consent() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let mut original = c.default_project();
        original.name = "Legacy".into();
        original.id = 1;
        original.revision = 1;
        let path = c.project_path(1);
        let cli = graph::Library {
            directory: dir.path(),
        };
        for (record, version, allowed) in [
            (json!(true), json!(1), true),
            (json!(true), json!(2), false),
            (json!("true"), json!(1), false),
            (json!(true), Value::Null, false),
            (Value::Null, json!(1), false),
        ] {
            let mut doc = original.encode();
            let cb = doc["nodes"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|n| n["kind"] == "core.chatbox")
                .unwrap();
            cb["settings"]["enabled"] = json!(true);
            cb["settings"]["consentConfirmed"] = record;
            cb["settings"]["consentVersion"] = version;
            fs::write(&path, doc.to_string()).unwrap();
            let p = c.read_project(1).unwrap();
            assert_eq!(p.routes.get("chat_chatbox").on, allowed);
            let op = graph::GraphOp::SetNodeEnabled {
                id: "out.chatbox".into(),
                enabled: true,
            };
            let result = cli.execute(
                graph::Request::MutateGraph {
                    id: 1,
                    ops: vec![op],
                },
                Some(1),
                true,
            );
            assert_eq!(result.is_ok(), allowed, "{result:?}");
            let result = match c.start_workflow(p.clone(), None).unwrap() {
                StartResult::Confirm(q) => c
                    .start_workflow(p, Some((&q, StartChoice::UseSaved)))
                    .unwrap(),
                result => result,
            };
            let StartResult::Ready(plan) = result else {
                panic!()
            };
            assert!(c.activate_workflow(*plan, c.revoke_delivery()));
            assert_eq!(c.output_route(Some("chat_chatbox")).on, allowed);
            assert!(c.finish_workflow_stop(c.revoke_delivery()));
            assert!(c.running_workflow().is_none());
            // A session restore resumes switches against the retained plan.
            assert_eq!(c.output_route(Some("chat_chatbox")).on, allowed);
            let StartResult::Ready(resume) =
                c.start_workflow(c.active_project().unwrap(), None).unwrap()
            else {
                panic!()
            };
            assert!(c.activate_workflow(*resume, c.revoke_delivery()));
            assert_eq!(c.output_route(Some("chat_chatbox")).on, allowed);
        }
    }

    #[test]
    fn edited_talk_and_plugin_bits_cannot_grant_permission() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let mut p = c.default_project().duplicate("Conversation".into());
        p.graph = WorkflowTemplate::TalkAi.build_graph("1");
        let plugin = p.graph.add_node("core.plugin", [0, 0]).unwrap();
        let talk = p
            .graph
            .nodes
            .iter()
            .find(|n| n.kind == "core.talk_ai")
            .unwrap()
            .id
            .clone();
        p.sync_runtime_from_graph();
        let saved = c.save_project(p).unwrap();
        for allowed in [false, true] {
            let mut doc = saved.encode();
            for n in doc["nodes"].as_array_mut().unwrap() {
                if n["id"] == talk {
                    n["settings"]["enabled"] = json!(true);
                    n["settings"]["consentConfirmed"] = json!(true);
                    n["settings"]["consentVersion"] = json!(if allowed { 1 } else { 99 });
                }
            }
            fs::write(c.project_path(saved.id), doc.to_string()).unwrap();
            let loaded = c.read_project(saved.id).unwrap();
            assert!(loaded.unresolved.is_empty());
            assert_eq!(loaded.graph.node_is_enabled_in_graph(&talk), allowed);
            assert!(!loaded.graph.node_is_enabled_in_graph(&plugin));
            assert!(c.activate_workflow(loaded, c.revoke_delivery()));
            assert!(!c.talk_ai_active());
        }
        let mut doc = saved.encode();
        let node = doc["nodes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|n| n["id"] == plugin)
            .unwrap();
        node["settings"]["enabled"] = json!(true);
        node["settings"]["consentConfirmed"] = json!(true);
        node["settings"]["consentVersion"] = json!(1);
        fs::write(c.project_path(saved.id), doc.to_string()).unwrap();
        let blocked = c.read_project(saved.id).unwrap();
        assert!(!blocked.unresolved.is_empty());
        assert!(!c.can_select_project(&blocked));
        assert!(!c.activate_workflow(blocked, c.revoke_delivery()));
    }

    #[test]
    fn duplication_and_templates_never_transfer_a_grant() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        for template in [None, Some(WorkflowTemplate::TalkAi)] {
            let mut p = c.default_project();
            if let Some(t) = template {
                p.graph = t.build_graph("1");
            }
            let id = p
                .graph
                .nodes
                .iter()
                .find(|n| super::super::free_graph::requires_consent_kind(&n.kind))
                .unwrap()
                .id
                .clone();
            assert!(p.graph.set_node_enabled(&id, true).is_err());
            p.graph
                .nodes
                .iter_mut()
                .find(|n| n.id == id)
                .unwrap()
                .confirm_consent();
            p.graph.set_node_enabled(&id, true).unwrap();
            assert!(p.graph.node_is_enabled_in_graph(&id));
            let plugin = p.graph.add_node("core.plugin", [0, 0]).unwrap();
            assert!(p.graph.set_node_enabled(&plugin, true).is_err());
            let copy = p.duplicate("Copy".into());
            assert!(!copy.graph.node_is_enabled_in_graph(&id));
            assert!(!copy.graph.node_is_enabled_in_graph(&plugin));
            assert!(!copy.graph.nodes.iter().any(|n| n.consent_confirmed()));
        }
    }

    #[test]
    fn import_keeps_the_source_grant_local_to_its_original_workflow() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let mut p = c.default_project();
        p.name = "Approved".into();
        p.graph
            .nodes
            .iter_mut()
            .find(|n| n.id == "out.chatbox")
            .unwrap()
            .confirm_consent();
        let approved = c.save_project(p).unwrap();
        assert!(approved.routes.get("chat_chatbox").on);
        let path = dir.path().join("shared.json");
        fs::write(&path, c.shared_plan(&approved).unwrap()).unwrap();
        let imported = c.import_plan(&path, "Imported".into()).unwrap();
        assert!(!imported.routes.get("chat_chatbox").on);
        assert!(!imported.routes.get("mic_chatbox").on);
        assert!(c.activate_workflow(imported, c.revoke_delivery()));
        assert!(!c.output_route(Some("chat_chatbox")).on);
        assert!(c.activate_workflow(approved, c.revoke_delivery()));
        assert!(c.output_route(Some("chat_chatbox")).on);
    }

    #[test]
    fn default_workflow_cannot_activate_unconfirmed_chatbox() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let StartResult::Ready(default) = c.start_workflow(c.default_project(), None).unwrap()
        else {
            panic!()
        };
        assert!(c.activate_workflow(*default, c.revoke_delivery()));
        assert!(!c.output_route(Some("mic_chatbox")).on);
        assert!(!c.output_route(Some("chat_chatbox")).on);
        assert_eq!(c.running_workflow().unwrap().id, 0);
        assert!(c.active_project().is_none());
    }

    #[test]
    fn what_waits_for_consent_makes_no_other_version_of_the_default_workflow() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let captions = |on: bool| c.config().set("ROUTE_SWITCHES", json!({ "speaker_caption": { "on": on } })).unwrap();
        captions(false);
        for send in [false, true] {
            c.config().write(keys::SEND_MESSAGE_TO_VRC, send).unwrap();
            assert!(c.activate_workflow(c.default_project(), c.revoke_delivery()));
            // It runs with the chatbox off, and turning it on again would change nothing.
            assert_ne!(c.running_workflow(), Some(c.default_project()));
            assert!(!c.output_route(Some("mic_chatbox")).on && !c.output_route(Some("chat_chatbox")).on, "{send}");
            assert!(!c.workflow_differs(&c.default_project()));
        }
        // A route that was off then stays off until the workflow is turned on again.
        captions(true);
        assert!(!c.output_route(Some("speaker_caption")).on);
        assert!(c.workflow_differs(&c.default_project()));
        assert!(c.activate_workflow(c.default_project(), c.revoke_delivery()));
        assert!(!c.workflow_differs(&c.default_project()));

        // Consent given in a saved workflow while it runs changes what is sent.
        let saved = save(&c, "A");
        assert!(c.activate_workflow(saved.clone(), c.revoke_delivery()));
        let mut agreed = saved;
        agreed.graph.nodes.iter_mut().find(|n| n.id == "out.chatbox").unwrap().confirm_consent();
        assert!(c.workflow_differs(&agreed));
    }

    #[test]
    fn languages_alone_make_no_other_version_of_the_default_workflow() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let mut routes = json!({ "speaker_caption": { "on": false }, "ocr_caption": { "translate": false } });
        c.config().set("ROUTE_SWITCHES", routes.clone()).unwrap();
        assert!(c.activate_workflow(c.default_project(), c.revoke_delivery()));
        let started = c.running_workflow().unwrap();

        // The settings lead its languages and its translator while it runs.
        c.config().write(keys::SELECTED_TAB_NO, "2".into()).unwrap();
        let preset = c.default_project();
        let mut targets = c.config().read(keys::SELECTED_TARGET_LANGUAGES);
        *targets.tab_mut("2").unwrap().first_mut().unwrap() = LanguageChoice::new("French", "France", true);
        c.config().write(keys::SELECTED_TARGET_LANGUAGES, targets).unwrap();
        let languages = c.default_project();
        let mut engines = c.config().read(keys::SELECTED_TRANSLATION_ENGINES);
        engines.set("2", "DeepL_API");
        c.config().store_computed(keys::SELECTED_TRANSLATION_ENGINES, engines);
        let translator = c.default_project();
        for (before, now) in [(&started, &preset), (&preset, &languages), (&languages, &translator)] {
            assert_ne!(before, now);
            assert!(!c.workflow_differs(now), "{}", now.languages());
        }
        // A route that waits for the next start is still told beside them.
        routes["speaker_caption"]["on"] = json!(true);
        c.config().set("ROUTE_SWITCHES", routes).unwrap();
        assert!(c.workflow_differs(&c.default_project()));

        // A saved workflow keeps its languages until it is applied again.
        let saved = save(&c, "A");
        assert!(c.activate_workflow(saved.clone(), c.revoke_delivery()));
        let mut edited = saved.clone();
        edited.tab = "1".into();
        edited.sync_graph();
        assert!(c.workflow_differs(&edited));
        edited = saved;
        edited.take_languages_of(&started);
        assert!(c.workflow_differs(&edited));
    }

    /// Runs `change` while another program has `file` open without `FILE_SHARE_DELETE`, as a virus
    /// scanner or a backup does for a moment. Windows then lets nothing replace or remove it.
    /// Once `change` was refused, `meanwhile` runs and the other program closes the file.
    #[cfg(windows)]
    fn while_another_program_reads<T: Send>(file: &Path, change: impl FnOnce() -> T + Send, meanwhile: impl FnOnce()) -> T {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
        let held = fs::File::options().read(true).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).open(file).unwrap();
        std::thread::scope(|scope| {
            let changing = scope.spawn(change);
            let refused = || config::REFUSED.lock().unwrap().iter().any(|refused| refused == file);
            // A change that gives up at the first refusal ends without being made again.
            while !changing.is_finished() && !refused() {
                std::thread::yield_now();
            }
            assert!(refused(), "the change was not made again");
            meanwhile();
            drop(held);
            changing.join().unwrap()
        })
    }

    #[cfg(windows)]
    fn names(c: &Core) -> Vec<String> {
        c.saved_projects().into_iter().map(|p| p.name).collect()
    }

    #[cfg(windows)]
    #[test]
    fn a_workflow_is_saved_while_another_program_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let mut a = save(&c, "A");
        a.name = "Edited".into();
        while_another_program_reads(&c.project_path(a.id), || c.save_project(a), || ()).unwrap();
        assert_eq!(names(&c), ["Edited"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_workflow_is_moved_while_another_program_reads_the_order() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let [a, b] = ["A", "B"].map(|name| save(&c, name).id);
        c.reorder_workflows(&[a, b]).unwrap();
        while_another_program_reads(&dir.path().join(ORDER), || c.reorder_workflows(&[b, a]), || ()).unwrap();
        assert_eq!(names(&c), ["B", "A"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_workflow_is_deleted_while_another_program_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let [a, _] = ["A", "B"].map(|name| save(&c, name));
        while_another_program_reads(&c.project_path(a.id), || c.delete_workflow(&a), || ()).unwrap();
        assert_eq!(names(&c), ["B"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_workflow_that_starts_while_its_deletion_waits_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let a = save(&c, "A");
        let start = || assert!(c.activate_workflow(a.clone(), c.delivery_epoch()));
        while_another_program_reads(&c.project_path(a.id), || c.delete_workflow(&a), start).unwrap_err();
        assert_eq!(c.active_project(), Some(a));
        assert_eq!(names(&c), ["A"]);
    }

    #[test]
    fn an_answer_stops_nothing_that_started_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let [a, b] = ["A", "B"].map(|name| save(&c, name));
        assert!(c.activate_workflow(a, c.revoke_delivery()));
        let asked = c.delivery_epoch();
        // Another screen switches to B before the stop that the answer allowed.
        assert!(c.activate_workflow(b.clone(), c.revoke_delivery()));
        let now = c.delivery_epoch();
        assert_eq!(c.revoke_delivery_since(asked), None);
        assert_eq!((c.delivery_epoch(), c.running_workflow()), (now, Some(b)));
        assert_eq!(c.revoke_delivery_since(now), Some(now + 1));
        assert_eq!(c.delivery_epoch(), now + 1);
        // The resources of a stop that a later one overtook stay as they are too.
        let overtaken = c.workflow_stop_targets(now, None);
        assert_eq!(c.stop_workflow_targets(overtaken), StopReport::default());
    }

    // CT-26
    #[test]
    fn stop_is_session_only_and_unknown_is_not_success() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let p = save(&c, "A");
        assert!(c.select_project(p.clone(), c.revoke_delivery()));
        let epoch = c.revoke_delivery();
        assert!(!c.finish_workflow_stop(epoch - 1));
        let before = c.delivery.lifecycle.lock().unwrap().generation;
        let start = c.delivery.begin_start();
        assert!(!c.finish_workflow_stop(epoch));
        drop(start);
        assert!(!c.finish_stop_generation(epoch, before));
        assert_eq!(c.running_workflow(), Some(p.clone()));
        let expired = c.workflow_stop_targets(c.delivery_epoch(), Some(Instant::now()));
        assert_eq!(c.stop_workflow_targets(expired), StopReport::default());
        let mut report = c.stop_workflow_resources();
        assert!(!report.complete());
        assert!(c.finish_workflow_stop(epoch));
        report.routes = StopState::Stopped;
        assert!(report.complete());
        assert!(c.running_workflow().is_none());
        assert_eq!(c.active_project(), Some(p));
        assert!(
            core(dir.path(), Services::default())
                .active_project()
                .is_none()
        );
    }
}
