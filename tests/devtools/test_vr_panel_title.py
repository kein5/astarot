"""The VR panel's window keeps the name tools list it by."""
from pathlib import Path
import re
import unittest


ROOT = Path(__file__).resolve().parents[2]


def window_title():
    rust = (ROOT / "src-tauri/src/lib.rs").read_text(encoding="utf-8")
    return re.search(r'\.title\("([^"]+)"\)', rust[rust.index('"vr_panel"'):]).group(1)


class VrPanelTitleTests(unittest.TestCase):
    def test_the_window_has_the_display_name(self):
        # Issue #535. The window is not shown, but it is the name tools list it by. The overlay
        # does not look for it by this name: the app hands the window over (#1491).
        self.assertTrue(window_title().startswith("ASTAROT "))
        surface = (ROOT / "native/vr-overlay/src/surface.rs").read_text(encoding="utf-8")
        self.assertNotIn("FindWindowW", surface)

    def test_document_title_matches_the_window(self):
        html = (ROOT / "src-ui/vr.html").read_text(encoding="utf-8")
        self.assertIn(f"<title>{window_title()}</title>", html)


if __name__ == "__main__":
    unittest.main()
