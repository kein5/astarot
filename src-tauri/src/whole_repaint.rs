//! Transparent windows while WebKitGTK draws without the GPU (Linux).
//!
//! With `WEBKIT_DISABLE_DMABUF_RENDERER` set to anything but `0` (as WebKit reads it), WebKitGTK
//! draws a page without the GPU, into shared memory. The AppImage's launcher sets it on NVIDIA
//! systems, where the GPU path fails (docs/internals/appimage.md). From WebKitGTK 2.54 this drawing
//! first clears the whole frame to the page's background, then draws only the parts that changed
//! (`NonCompositedFrameRenderer::renderFrame`). An opaque background hides that. On a transparent
//! page the clear wipes everything else, so a transparent window keeps only its last change: the
//! hexagram showed a rectangle of its card and lost its disc. Asking GTK to draw the window again
//! does not help, as the frame it is given holds only that change. WebKitGTK 2.52 does not do this.
//!
//! The hexagram (companion.rs) is always transparent. When this module says so, its page changes
//! a layer as large as the window on every frame while it is out, so every frame draws the whole
//! page (`src-ui/logics/common/wholeRepaint.ts`). The main window is made opaque instead (lib.rs).

/// The global the page reads. The same name is in `wholeRepaint.ts`; a test checks both.
pub const GLOBAL: &str = "__ASTAROT_REPAINT_WHOLE__";

/// The first WebKitGTK (major, minor) that clears the whole frame for a change.
const FIRST_AFFECTED: (u32, u32) = (2, 54);

/// Whether a transparent page has to draw itself whole on every frame: WebKit draws without the
/// GPU (`variable` is `WEBKIT_DISABLE_DMABUF_RENDERER`, read as WebKit reads it) and its `version`
/// (major, minor) clears the whole frame for a change.
fn needed(variable: Option<&std::ffi::OsStr>, version: (u32, u32)) -> bool {
    variable.is_some_and(|value| value != "0") && version >= FIRST_AFFECTED
}

/// The script that tells a transparent window's page to draw itself whole on every frame, or None
/// where it need not.
pub(crate) fn script() -> Option<String> {
    // SAFETY: both only return numbers compiled into the WebKitGTK that is loaded.
    let version = unsafe { (webkit2gtk::ffi::webkit_get_major_version(), webkit2gtk::ffi::webkit_get_minor_version()) };
    needed(std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").as_deref(), version).then(|| format!("window.{GLOBAL} = true;"))
}

#[cfg(test)]
mod tests {
    use super::{GLOBAL, needed};
    use std::ffi::OsStr;

    #[test]
    fn only_drawing_without_the_gpu_from_webkitgtk_2_54_needs_it() {
        let set = |value: &'static str| Some(OsStr::new(value));
        for (variable, version, expected) in [
            // The launcher's value on NVIDIA, and any other value but 0, as WebKit reads it.
            (set("1"), (2, 54), true),
            (set("yes"), (2, 54), true),
            (set(""), (2, 54), true),
            (set("1"), (2, 56), true),
            (set("1"), (3, 0), true),
            // The GPU path, chosen or left alone.
            (set("0"), (2, 54), false),
            (None, (2, 54), false),
            // Before 2.54 the frame is not cleared whole.
            (set("1"), (2, 52), false),
            (set("1"), (2, 53), false),
        ] {
            assert_eq!(needed(variable, version), expected, "{variable:?} {version:?}");
        }
    }

    #[test]
    fn the_script_sets_the_global_the_page_reads() {
        let page = include_str!("../../src-ui/logics/common/wholeRepaint.ts");
        assert!(page.contains(&format!("\"{GLOBAL}\"")), "wholeRepaint.ts reads {GLOBAL}");
    }
}
