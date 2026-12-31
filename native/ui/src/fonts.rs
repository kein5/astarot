//! The default UI font for the language shown when CPUI opens the window.
use segal_cpui::FontStrategy;
use std::path::Path;

/// Search the same resource folders as Segal. A partial installation can still
/// use Segal's regular bundled font or its system fonts.
pub fn discover_ui_font(language: &str, roots: &[&Path]) -> FontStrategy {
    if language.split(['-', '_']).next().is_some_and(|tag| tag.eq_ignore_ascii_case("ko")) {
        for root in roots {
            for dir in [root.join("fonts"), root.join("_internal/fonts")] {
                let path = dir.join("PretendardVariable.ttf");
                if path.is_file() {
                    return FontStrategy::FontFile { path, fallback_os: true };
                }
            }
        }
    }
    FontStrategy::discover_bundled_in(roots)
}
