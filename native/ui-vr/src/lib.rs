//! CPUI software-rendered VR panel views bridged to `astarot-vr-overlay`'s
//! [`PanelSurface`](astarot_vr_overlay::surface::PanelSurface).
//!
//! Renders VR panel screens via [`cpui::Offscreen`] using `segal-cpui` tokens and publishes
//! tightly packed BGRA frames directly into [`astarot_vr_overlay::surface::PageHandoff`], keeping
//! OpenVR transport isolated inside `native/vr-overlay` and desktop views isolated inside
//! `native/ui`.

pub mod host;
mod page;
pub mod routes;

pub use host::{DEFAULT_VR_PANEL_SIZE, VrPanelHost, argb_pixels_to_bgra_frame};
pub use page::VrPage;
pub use routes::{VrRoutePreset, VrRoutesPanel, VrRoutesState};
