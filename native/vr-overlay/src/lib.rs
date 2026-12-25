//! The SteamVR overlays of ASTAROT (`src-python/models/overlay/`, issue #282).
//!
//! Codename: Nuberus (#689; the table is in `docs/internals/project-rename.md`).
//!
//! - [`engine`]: the overlay thread. It waits for SteamVR, makes the overlays, keeps their
//!   positions, fades the subtitles out and takes the controllers (laser, grabbing, scaling).
//! - [`panes`]: the pages the app draws inside VR, the launcher on the wrist and its panel.
//! - [`subtitle`] and [`fonts`]: the pictures of the small and the large log.
//! - [`runtime`]: what the engine asks of SteamVR, with the real one in [`openvr`] (the
//!   `openvr_api` library is loaded when SteamVR runs) and stand-ins in tests. [`shared`]
//!   lets the overlays and the clipboard share one connection, as OpenVR has one per process.
//! - [`registration`]: ASTAROT in SteamVR's list of applications, so that SteamVR can start it
//!   with itself (#1384).
//! - [`layout`], [`math`], [`pose`], [`timing`]: the pose math, the hit pixels and the fades,
//!   checked against the Python overlay on recorded cases.
//!
//! Nothing here logs user text: the engine's log lines name steps and sizes only.

pub mod canvas;
pub mod engine;
pub mod fonts;
pub mod layout;
pub mod math;
pub mod openvr;
pub mod panes;
pub mod pose;
pub mod process;
pub mod registration;
pub mod runtime;
pub mod shared;
pub mod subtitle;
pub mod timing;

#[cfg(test)]
mod reference_tests;
