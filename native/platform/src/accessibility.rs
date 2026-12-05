//! OS accessibility preferences (reduced motion, etc.).

/// Reads OS-level accessibility preferences that CPUI 0.1.3 does not query automatically.
pub trait AccessibilityService: Send + Sync {
    /// Returns `true` when the user or OS requests reduced UI animations.
    fn prefers_reduced_motion(&self) -> bool;
}

/// Minimal OS-backed implementation.
///
/// On Windows, queries `SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION)`.
/// On other platforms, returns `false` unless `ASTAROT_REDUCED_MOTION=1` is set.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsAccessibility;

impl AccessibilityService for OsAccessibility {
    fn prefers_reduced_motion(&self) -> bool {
        if std::env::var("ASTAROT_REDUCED_MOTION").as_deref() == Ok("1") {
            return true;
        }
        os_prefers_reduced_motion()
    }
}

#[cfg(windows)]
fn os_prefers_reduced_motion() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut client_area_animation: i32 = 1;
    // SAFETY: `client_area_animation` is a valid aligned `BOOL` (`i32`) out-parameter for
    // `SPI_GETCLIENTAREAANIMATION` as documented by Win32 `SystemParametersInfoW`.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            std::ptr::from_mut(&mut client_area_animation).cast(),
            0,
        )
    };
    ok != 0 && client_area_animation == 0
}

#[cfg(not(windows))]
fn os_prefers_reduced_motion() -> bool {
    false
}
