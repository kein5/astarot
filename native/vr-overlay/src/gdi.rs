//! GDI's selection of an object into a device context, held by a guard (#1354), for the VR panel's capture.
//!
//! A bitmap selected into a device context belongs to it until another object is selected in its
//! place: `GetDIBits` must not read it then, and `DeleteObject` cannot free it. [`SelectedObject`]
//! selects an object and selects the one it replaced back when it is dropped, on every way out of
//! the scope that holds it. `native/ocr-runtime/src/capture/gdi.rs` is the same guard for chat reading's
//! capture; the two crates share no Windows code.

use windows::Win32::Graphics::Gdi::{HDC, HGDIOBJ, SelectObject};

/// An object selected into a device context; dropping it selects the previous object back.
pub(crate) struct SelectedObject {
    dc: HDC,
    previous: HGDIOBJ,
}

impl SelectedObject {
    /// Selects `object` into `dc`; `None` when GDI refuses, and then nothing changed.
    pub(crate) fn select(dc: HDC, object: HGDIOBJ) -> Option<SelectedObject> {
        let previous = unsafe { SelectObject(dc, object) };
        (!previous.is_invalid()).then_some(SelectedObject { dc, previous })
    }
}

impl Drop for SelectedObject {
    fn drop(&mut self) {
        unsafe { SelectObject(self.dc, self.previous) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::{CreateBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetCurrentObject, OBJ_BITMAP};

    #[test]
    fn the_object_replaced_is_selected_again_when_the_guard_goes() {
        unsafe {
            let dc = CreateCompatibleDC(None);
            assert!(!dc.is_invalid());
            let bitmap = CreateBitmap(4, 4, 1, 32, None);
            assert!(!bitmap.is_invalid());
            let before = GetCurrentObject(dc, OBJ_BITMAP);
            {
                let _selected = SelectedObject::select(dc, bitmap.into()).expect("a memory DC takes a bitmap");
                assert_eq!(GetCurrentObject(dc, OBJ_BITMAP), HGDIOBJ::from(bitmap));
            }
            assert_eq!(GetCurrentObject(dc, OBJ_BITMAP), before, "the DC's own bitmap is back");
            assert!(DeleteObject(bitmap.into()).as_bool(), "a bitmap no DC holds is freed");
            assert!(DeleteDC(dc).as_bool());
        }
    }
}
