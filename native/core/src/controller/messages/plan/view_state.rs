//! Local-only revisit state for the node graph canvas (`graph-view-state.json`).
//!
//! Stores the last edited plan ID, per-plan viewport (`zoom`, `pan`), and wheel zoom preference
//! inside `state_dir`. Never exported in shared presets and never modifies `config.json`.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::project_file;

const VIEW_STATE_FILE: &str = "graph-view-state.json";
const VIEW_STATE_SCHEMA: u32 = 1;

/// The zoom the user sets in the canvas viewport (22%..=180%, per screen rules).
pub const ZOOM_MIN: f32 = 0.22;
pub const ZOOM_MAX: f32 = 1.80;
/// Fit View goes on under [`ZOOM_MIN`] until every node shows. This shows nodes at both ends of the
/// allowed coordinates in a canvas 64 px wide.
pub const ZOOM_FIT_MIN: f32 = 0.0004;
/// Allowed viewport pan bounds (covers allowed node coordinates `±50_000` at `ZOOM_MAX` plus viewport margin).
pub const PAN_LIMIT: f32 = 120_000.0;

/// Saved camera state for one plan.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedViewport {
    pub zoom: f32,
    pub pan: [f32; 2],
}

impl SavedViewport {
    /// Returns a finite, clamped copy safe to apply to the canvas.
    pub fn sanitized(self) -> Option<Self> {
        if !self.zoom.is_finite() || !self.pan[0].is_finite() || !self.pan[1].is_finite() {
            return None;
        }
        Some(Self {
            zoom: self.zoom.clamp(ZOOM_FIT_MIN, ZOOM_MAX),
            pan: [self.pan[0].clamp(-PAN_LIMIT, PAN_LIMIT), self.pan[1].clamp(-PAN_LIMIT, PAN_LIMIT)],
        })
    }
}

/// Persisted UI revisit state for the node graph canvas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphViewState {
    #[serde(default = "default_schema")]
    pub schema: u32,
    /// Last edited plan ID (`0` = default plan).
    #[serde(default)]
    pub last_plan_id: u64,
    /// Whether bare mouse wheel zooms the canvas (Decision 366 Q2 default: `true`).
    #[serde(default = "default_on")]
    pub wheel_zoom: bool,
    /// Active edge motion also respects the system reduced-motion preference.
    #[serde(default = "default_on")]
    pub animate_edges: bool,
    /// Shared across workflows, local to this installation.
    #[serde(default)]
    pub wiring_hint_seen: bool,
    /// Independent of the hint for an unconnected input in the inspector.
    #[serde(default)]
    pub empty_workflow_hint_seen: bool,
    /// Whether the Log page shows the simplified chat bubble layout instead of the detail table.
    #[serde(default)]
    pub log_bubble_view: bool,
    /// Saved viewport keyed by decimal plan ID.
    #[serde(default)]
    pub viewports: BTreeMap<String, SavedViewport>,
}

const fn default_schema() -> u32 {
    VIEW_STATE_SCHEMA
}

const fn default_on() -> bool {
    true
}

impl Default for GraphViewState {
    fn default() -> Self {
        Self {
            schema: VIEW_STATE_SCHEMA,
            last_plan_id: 0,
            wheel_zoom: true,
            animate_edges: true,
            wiring_hint_seen: false,
            empty_workflow_hint_seen: false,
            log_bubble_view: false,
            viewports: BTreeMap::new(),
        }
    }
}

impl GraphViewState {
    pub fn path_in(state_dir: &Path) -> PathBuf {
        state_dir.join(VIEW_STATE_FILE)
    }

    pub fn viewport_for(&self, plan_id: u64) -> Option<SavedViewport> {
        self.viewports.get(&plan_id.to_string()).copied().and_then(SavedViewport::sanitized)
    }

    pub fn set_viewport(&mut self, plan_id: u64, viewport: SavedViewport) {
        if let Some(clean) = viewport.sanitized() {
            self.viewports.insert(plan_id.to_string(), clean);
        }
    }

    /// Reads the saved view state from `state_dir`. Missing or corrupt files return `Default`.
    pub fn load(state_dir: &Path) -> Self {
        let path = Self::path_in(state_dir);
        let Ok(bytes) = project_file::read_bytes(&path) else {
            return Self::default();
        };
        let Ok(mut state) = serde_json::from_slice::<Self>(&bytes) else {
            return Self::default();
        };
        if state.schema != VIEW_STATE_SCHEMA {
            return Self::default();
        }
        state.viewports.retain(|_, v| v.sanitized().is_some());
        for v in state.viewports.values_mut() {
            if let Some(clean) = v.sanitized() {
                *v = clean;
            }
        }
        state
    }

    /// Atomically writes the view state into `state_dir`.
    pub fn save(&self, state_dir: &Path) -> io::Result<()> {
        fs::create_dir_all(state_dir)?;
        let path = Self::path_in(state_dir);
        let tmp = state_dir.join(format!("{VIEW_STATE_FILE}.tmp-{}", std::process::id()));
        let bytes = serde_json::to_vec_pretty(self).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
        if bytes.len() as u64 > project_file::LIMIT {
            return Err(io::Error::from(io::ErrorKind::FileTooLarge));
        }
        fs::write(&tmp, &bytes)?;
        fs::rename(&tmp, &path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_state_round_trips_last_plan_and_viewport_and_ignores_corrupt_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = GraphViewState::default();
        assert!(state.wheel_zoom);
        let old: GraphViewState = serde_json::from_str("{}").unwrap();
        assert!(old.animate_edges);
        assert!(!old.wiring_hint_seen);
        assert!(!old.empty_workflow_hint_seen);
        assert!(!old.log_bubble_view);
        state.empty_workflow_hint_seen = true;
        state.log_bubble_view = true;
        state.animate_edges = false;
        state.last_plan_id = 3;
        state.set_viewport(3, SavedViewport { zoom: 1.35, pan: [-120.0, 48.0] });
        state.save(dir.path()).unwrap();

        let loaded = GraphViewState::load(dir.path());
        assert_eq!(loaded.last_plan_id, 3);
        assert!(!loaded.animate_edges);
        assert!(!loaded.wiring_hint_seen);
        assert!(loaded.empty_workflow_hint_seen);
        assert!(loaded.log_bubble_view);
        assert_eq!(loaded.viewport_for(3), Some(SavedViewport { zoom: 1.35, pan: [-120.0, 48.0] }));

        // A view of a large graph comes back as it was. One no camera can show does not.
        for (saved, shown) in [(0.09, Some(0.09)), (ZOOM_FIT_MIN, Some(ZOOM_FIT_MIN)), (0.0, Some(ZOOM_FIT_MIN)), (7.0, Some(ZOOM_MAX)), (f32::NAN, None)] {
            assert_eq!(SavedViewport { zoom: saved, pan: [0.0; 2] }.sanitized().map(|view| view.zoom), shown, "{saved}");
        }

        // Corrupt file gracefully falls back to default without panicking.
        fs::write(GraphViewState::path_in(dir.path()), b"{corrupt").unwrap();
        assert_eq!(GraphViewState::load(dir.path()), GraphViewState::default());
    }
}
