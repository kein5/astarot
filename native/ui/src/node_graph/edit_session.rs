//! The open workflow and its edits. There is only one: an edit is saved or dropped when the user
//! leaves the workflow ([`super::leave`]), so nothing unsaved waits behind another workflow and
//! no undo step outlives the visit it was made in.

use astarot_core::controller::messages::plan::Project;

/// Maximum undo entries kept for the open workflow.
const MAX_UNDO: usize = 64;

/// The ID of a new workflow until its first save gives it one of its own.
pub(super) const UNSAVED_ID: u64 = u64::MAX;

/// Returns whether `plan_id` is the open new workflow, which no file holds yet.
pub const fn is_unsaved_plan_id(plan_id: u64) -> bool {
    plan_id == UNSAVED_ID
}

/// How the file stands to the version the edits began from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SavedFile {
    /// It still holds that version.
    Same,
    /// Something else saved it since. The core refuses to save over that version.
    Changed,
    /// The library cannot read it.
    Missing,
}

/// Where the open workflow came from.
#[derive(Debug, Clone)]
enum Origin {
    /// A template or a copy: no file holds it. `untouched` is how the app made the copy that the
    /// first edit of the default goes to.
    New { untouched: Option<Box<Project>> },
    Saved { base: Box<Project>, file: SavedFile },
}

/// What a look at the library did to the open workflow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reload {
    No,
    /// The newer saved version took the place of an unedited one.
    Taken,
    /// As [`Reload::Taken`], and undo steps of the version before went with it.
    TakenWithoutHistory,
}

#[derive(Debug, Clone)]
pub(super) struct EditSession {
    origin: Origin,
    pub(super) project: Project,
    undo: Vec<Project>,
    redo: Vec<Project>,
    /// Counts edits, undos and redos, so that a notice's Undo belongs to one of them.
    edit_seq: u64,
}

impl EditSession {
    pub(super) fn open(saved: Project) -> Self {
        let origin = Origin::Saved { base: Box::new(saved.clone()), file: SavedFile::Same };
        Self { origin, project: saved, undo: Vec::new(), redo: Vec::new(), edit_seq: 0 }
    }

    pub(super) fn new(project: Project) -> Self {
        Self { origin: Origin::New { untouched: None }, project, undo: Vec::new(), redo: Vec::new(), edit_seq: 0 }
    }

    /// A copy the user did not ask for: only the edits made to it are worth keeping.
    pub(super) fn copy_for_an_edit(project: Project) -> Self {
        Self { origin: Origin::New { untouched: Some(Box::new(project.clone())) }, ..Self::new(project) }
    }

    /// A copy of everything in `self`, the edits that were undone included. `copy_of` makes the
    /// copy of each step, so that going back to one brings back none of its grants.
    pub(super) fn copy_with_history(&self, copy_of: impl Fn(&Project) -> Project) -> Self {
        let steps = |steps: &[Project]| steps.iter().map(&copy_of).collect();
        Self { undo: steps(&self.undo), redo: steps(&self.redo), ..Self::new(copy_of(&self.project)) }
    }

    pub(super) fn id(&self) -> u64 {
        match &self.origin {
            Origin::New { .. } => UNSAVED_ID,
            Origin::Saved { base, .. } => base.id,
        }
    }

    pub(super) fn is_new(&self) -> bool {
        matches!(self.origin, Origin::New { .. })
    }

    /// The state of the file, or `None` for a new workflow.
    pub(super) fn file(&self) -> Option<SavedFile> {
        match self.origin {
            Origin::New { .. } => None,
            Origin::Saved { file, .. } => Some(file),
        }
    }

    /// Whether the file the edits began from can no longer be saved over.
    pub(super) fn has_lost_its_file(&self) -> bool {
        matches!(self.file(), Some(SavedFile::Changed | SavedFile::Missing))
    }

    pub(super) fn is_missing(&self) -> bool {
        self.file() == Some(SavedFile::Missing)
    }

    /// Whether every edit of a copy made for them was undone, so that nothing of the user's is in it.
    pub(super) fn is_untouched(&self) -> bool {
        matches!(&self.origin, Origin::New { untouched: Some(copy) } if **copy == self.project)
    }

    /// Whether the workflow is not what a file holds: it was edited, no file holds it, or it is
    /// what is left of a version whose file changed or went.
    pub(super) fn has_unsaved_edits(&self) -> bool {
        match &self.origin {
            Origin::New { .. } => true,
            Origin::Saved { base, file } => *file != SavedFile::Same || **base != self.project,
        }
    }

    /// Follows the library. An edited workflow is never replaced, nor is one whose edits were
    /// undone and can come back: its file is only noted as changed or missing, and the user
    /// decides when leaving or saving it.
    pub(super) fn follow(&mut self, saved: Option<&Project>) -> Reload {
        let Origin::Saved { base, file } = &mut self.origin else { return Reload::No };
        let Some(saved) = saved else {
            *file = SavedFile::Missing;
            return Reload::No;
        };
        if **base == *saved {
            *file = SavedFile::Same;
            return Reload::No;
        }
        // The revision decides, as in the core. The same revision can read differently after a
        // plugin was registered or removed on this device.
        let same_revision = base.revision == saved.revision;
        if **base != self.project || (!same_revision && !self.redo.is_empty()) {
            *file = if same_revision { SavedFile::Same } else { SavedFile::Changed };
            return Reload::No;
        }
        let had_history = self.can_undo() || self.can_redo();
        *self = Self::open(saved.clone());
        if had_history { Reload::TakenWithoutHistory } else { Reload::Taken }
    }

    pub(super) fn edit_seq(&self) -> u64 {
        self.edit_seq
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(super) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub(super) fn push_undo(&mut self, snapshot: Project) {
        if self.undo.len() >= MAX_UNDO {
            self.undo.remove(0);
        }
        self.undo.push(snapshot);
        self.redo.clear();
        self.edit_seq = self.edit_seq.wrapping_add(1);
    }

    pub(super) fn undo(&mut self) -> bool {
        let Some(prev) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(&mut self.project, prev));
        self.edit_seq = self.edit_seq.wrapping_add(1);
        true
    }

    pub(super) fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(&mut self.project, next));
        self.edit_seq = self.edit_seq.wrapping_add(1);
        true
    }

    /// Ends the undo steps with the visit to the graph page they were made in.
    pub(super) fn forget_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved() -> Project {
        crate::node_graph::tests::sample_projects().saved.remove(0)
    }

    fn newer(of: &Project, name: &str) -> Project {
        let mut next = of.clone();
        next.revision += 1;
        next.name = name.into();
        next
    }

    fn rename(session: &mut EditSession, name: &str) {
        session.push_undo(session.project.clone());
        session.project.name = name.into();
    }

    #[test]
    fn only_what_no_file_holds_is_unsaved() {
        let file = saved();
        let mut session = EditSession::open(file.clone());
        assert!(!session.has_unsaved_edits());
        rename(&mut session, "Edited");
        assert!(session.has_unsaved_edits());
        assert!(session.undo() && !session.has_unsaved_edits());
        assert!(session.redo() && session.has_unsaved_edits());

        let new = EditSession::new(file.duplicate("Copy".into()));
        assert!(new.has_unsaved_edits(), "a copy is lost on leaving although nothing in it was edited");
        assert_eq!((new.id(), new.file()), (UNSAVED_ID, None));
    }

    #[test]
    fn a_newer_file_takes_the_place_of_an_unedited_workflow() {
        let file = saved();
        let next = newer(&file, "Newer");
        let mut session = EditSession::open(file.clone());
        assert_eq!(session.follow(Some(&file)), Reload::No);
        assert_eq!(session.follow(Some(&next)), Reload::Taken);
        assert_eq!(session.project, next);
        let last = newer(&next, "Last");
        rename(&mut session, "Edited");
        rename(&mut session, &next.name);
        assert_eq!(session.follow(Some(&last)), Reload::TakenWithoutHistory);
        assert_eq!(session.project, last);
        assert!(!session.can_undo() && !session.can_redo());

        // The same revision read anew after a plugin was registered: nothing else saved it.
        rename(&mut session, "Edited");
        assert!(session.undo());
        let mut same = last.clone();
        same.name = "Read anew".into();
        assert_eq!(session.follow(Some(&same)), Reload::TakenWithoutHistory);
        assert_eq!(session.project, same);
    }

    #[test]
    fn undoing_the_last_edit_does_not_let_a_newer_file_take_the_redo_step() {
        let file = saved();
        let next = newer(&file, "Newer");
        for changed_first in [false, true] {
            let mut session = EditSession::open(file.clone());
            rename(&mut session, "Edited");
            if changed_first {
                assert_eq!(session.follow(Some(&next)), Reload::No);
            }
            assert!(session.undo());
            assert_eq!(session.follow(Some(&next)), Reload::No);
            assert_eq!((session.file(), &session.project), (Some(SavedFile::Changed), &file));
            assert!(session.has_unsaved_edits(), "the user decides, so leaving asks");
            assert!(session.redo());
            assert_eq!(session.project.name, "Edited");
        }
    }

    #[test]
    fn edits_stay_when_the_file_changes_or_goes() {
        let file = saved();
        let next = newer(&file, "Newer");
        let mut session = EditSession::open(file.clone());
        rename(&mut session, "Edited");
        for (library, state) in [
            (Some(&next), SavedFile::Changed),
            (None, SavedFile::Missing),
            (Some(&file), SavedFile::Same),
        ] {
            assert_eq!(session.follow(library), Reload::No);
            assert_eq!(session.file(), Some(state));
            assert_eq!(session.project.name, "Edited");
            assert!(session.can_undo());
        }
        // A plugin registered on this device reads into the same revision.
        let mut same = next.clone();
        same.revision = file.revision;
        assert_eq!(session.follow(Some(&same)), Reload::No);
        assert_eq!(session.file(), Some(SavedFile::Same));

        // The last copy of an unedited workflow is one too, until the file is back.
        let mut session = EditSession::open(file.clone());
        assert_eq!(session.follow(None), Reload::No);
        assert!(session.is_missing() && session.has_unsaved_edits());
        assert_eq!(session.follow(Some(&file)), Reload::No);
        assert!(!session.has_unsaved_edits());
        let mut new = EditSession::new(file.duplicate("Copy".into()));
        assert_eq!(new.follow(None), Reload::No);
        assert!(!new.is_missing());
    }

    #[test]
    fn a_new_edit_drops_redo_and_the_oldest_step_past_the_limit() {
        let mut session = EditSession::open(saved());
        for n in 0..=MAX_UNDO {
            rename(&mut session, &n.to_string());
        }
        let seq = session.edit_seq();
        assert_eq!(session.undo.len(), MAX_UNDO);
        assert_eq!(session.undo[0].name, "0");
        assert!(session.undo());
        assert_ne!(session.edit_seq(), seq);
        rename(&mut session, "Other");
        assert!(!session.redo());
        session.forget_history();
        assert!(!session.undo());
        assert_eq!(session.project.name, "Other");
    }

    #[test]
    fn a_copy_with_its_history_brings_back_no_grant() {
        let consented = |project: &mut Project, yes: bool| {
            let sink = project.graph.nodes.iter_mut().find(|n| n.kind == "core.chatbox").unwrap();
            sink.settings.insert("consentConfirmed".into(), yes.into());
            sink.settings.insert("consentVersion".into(), 1.into());
            sink.settings.insert("enabled".into(), yes.into());
        };
        let agreed = |project: &Project| project.graph.nodes.iter().any(|n| n.kind == "core.chatbox" && n.consent_confirmed());
        let mut session = EditSession::open(saved());
        for _ in 0..2 {
            session.push_undo(session.project.clone());
            consented(&mut session.project, true);
        }
        assert!(session.undo());
        assert!(agreed(&session.project) && agreed(&session.redo[0]) && !session.undo.is_empty());

        let mut copy = session.copy_with_history(|step| step.duplicate(format!("Copy of {}", step.name)));
        assert!(copy.is_new() && copy.undo() && copy.redo() && copy.redo());
        for step in copy.undo.iter().chain(&copy.redo).chain([&copy.project]) {
            assert!(!agreed(step));
            assert_eq!((step.id, step.revision, step.name.as_str()), (0, 0, "Copy of Plan A"));
        }
    }
}
