//! The words and choices the settings screen shows for a value: sizes, fonts, compute devices,
//! precisions, failures and the overview's rows.
use super::*;

/// The size the slider's move from `old` to `new` gives. The slider goes by [`UI_SCALING_STEP`]
/// from where it is, so from a size saved between two steps (115) it would stay between them
/// (125, 135). The move ends on a step instead: the next one in the direction moved.
pub fn onto_ui_scaling_steps(old: u32, new: u32) -> u32 {
    let below = new / UI_SCALING_STEP * UI_SCALING_STEP;
    let above = below + UI_SCALING_STEP;
    if below == new {
        new
    } else if new > old {
        // Never back past where the slider was: a small move up (115 to 116) goes to 120.
        if below > old { below } else { above }
    } else if above < old {
        above
    } else {
        below
    }
}

/// Formats the applied UI scaling label, distinguishing out-of-range saved values from the
/// clamped value applied to [`SegalTheme`].
pub fn format_scaling_label(saved: u32, applied: i64) -> String {
    if i64::from(saved) == applied {
        format!("{applied}%")
    } else {
        tr!(text::display::SCALING_CLAMPED, applied = applied, saved = saved).to_string()
    }
}

/// Formats a persistence failure reason reported by `Config::persistence_status`.
pub fn format_save_failure_message(reason: &str) -> String {
    if reason == "load_failed" {
        tr!(text::status::SAVE_BLOCKED).to_string()
    } else {
        let advice = match reason {
            "permission_denied" => text::status::SAVE_PERMISSION,
            "disk_full" => text::status::SAVE_SPACE,
            "read_only" => text::status::SAVE_READ_ONLY,
            _ => text::status::SAVE_WRITE,
        };
        tr!(text::status::SAVE_FAILED, reason = advice.to_string()).to_string()
    }
}

/// Formats the warning banner shown when a malformed `config.json` was moved aside at start-up.
pub fn format_unreadable_backup_message(backup_path: &Path) -> String {
    tr!(text::status::UNREADABLE_BACKUP, path = backup_path.display().to_string()).to_string()
}

/// The fonts the text is drawn with, for the status line: in the order the font set puts them,
/// so the first one named is the one seen. A font file is named by its file name alone.
pub fn font_summary(font: &FontConfig) -> String {
    let packaged = packaged_font(&font.strategy).map(|packaged| match packaged {
        PackagedFont::Embedded => tr!(text::fonts::BUNDLED).to_string(),
        PackagedFont::File { file_name, .. } => file_name,
    });
    match (&font.user_family, packaged) {
        (Some(family), Some(packaged)) => {
            tr!(text::fonts::THEN, first = family, second = packaged).to_string()
        }
        (Some(family), None) => tr!(text::fonts::OS_PREFERRED, family = family).to_string(),
        (None, Some(packaged)) => packaged,
        (None, None) => tr!(text::fonts::OS_DEFAULT).to_string(),
    }
}

/// The name the list of fonts shows for the font the app is packaged with.
pub fn packaged_font_label(strategy: &FontStrategy) -> Option<String> {
    Some(match packaged_font(strategy)? {
        PackagedFont::Embedded => tr!(text::fonts::PACKAGED).to_string(),
        PackagedFont::File { family, .. } => {
            tr!(text::fonts::PACKAGED_FAMILY, family = family).to_string()
        }
    })
}

pub(super) fn compute_device_key(device: &ComputeDevice) -> String {
    format!("{}:{}:{}", device.device, device.device_index, device.device_name)
}

/// The devices offered, each under the name the Tauri app shows
/// (`computeDeviceOptions.ts`): the processor is "CPU", a GPU keeps its own name, devices of
/// one name are told apart by a number, and a device that works only after a restart says so.
pub fn compute_device_options(devices: &[ComputeDevice]) -> Vec<(String, String)> {
    let shown = |name: &str| if name.eq_ignore_ascii_case("cpu") { "CPU".to_string() } else { name.to_string() };
    let mut seen: Vec<(&str, usize)> = Vec::new();
    devices
        .iter()
        .map(|device| {
            let name = device.device_name.as_str();
            let mut label = shown(name);
            if devices.iter().filter(|other| other.device_name == name).count() > 1 {
                let index = match seen.iter_mut().find(|(seen_name, _)| *seen_name == name) {
                    Some((_, next)) => {
                        *next += 1;
                        *next - 1
                    }
                    None => {
                        seen.push((name, 1));
                        0
                    }
                };
                label = format!("{label}:{index}");
            }
            if device.restart_required {
                label = tr!(compute_text::AFTER_RESTART, device = &label).to_string();
            }
            (compute_device_key(device), label)
        })
        .collect()
}

/// From the smallest model to the most precise, as the Tauri app orders them.
const COMPUTE_TYPE_ORDER: [&str; 10] = [
    "auto",
    "int4",
    "int8",
    "int8_bfloat16",
    "int8_float16",
    "int8_float32",
    "bfloat16",
    "float16",
    "int16",
    "float32",
];

/// The precisions offered, named as the Tauri app names them (`computeDeviceOptions.ts`): in the
/// order of [`COMPUTE_TYPE_ORDER`], "auto" as 「自動」, and the two ends saying which way they lean.
/// A saved precision the device does not list stays in the list, marked as the current setting.
pub(super) fn build_compute_type_options(
    supported: &[String],
    current: &str,
) -> Vec<(String, String)> {
    let ordered: Vec<&str> =
        COMPUTE_TYPE_ORDER.into_iter().filter(|id| supported.iter().any(|t| t == id)).collect();
    let last = ordered.len().saturating_sub(1);
    let mut options: Vec<(String, String)> = ordered
        .iter()
        .enumerate()
        .map(|(index, id)| {
            let label = if index == 0 && *id == "auto" {
                tr!(compute_text::TYPE_TEMPLATE_AUTO).to_string()
            } else if index == 1 {
                tr!(compute_text::TYPE_TEMPLATE_LOW, type_name = *id).to_string()
            } else if index == last {
                tr!(compute_text::TYPE_TEMPLATE_HIGH, type_name = *id).to_string()
            } else {
                (*id).to_string()
            };
            ((*id).to_string(), label)
        })
        .collect();
    if options.is_empty() {
        options.push(("auto".to_string(), tr!(compute_text::TYPE_TEMPLATE_AUTO).to_string()));
    }
    if !current.is_empty() && !options.iter().any(|(v, _)| v == current) {
        options.push((current.to_string(), tr!(text::CURRENT_VALUE, value = current).to_string()));
    }
    options
}

/// The fonts offered. The first, saved as an empty name, is "no font chosen": the packaged font
/// when the app has one, otherwise the system's Japanese fonts. The core's default family is
/// left out: saved, it reads as "not chosen" again, so it could not be picked.
pub(super) fn build_font_options(current_family: &str, strategy: &FontStrategy) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = PRESET_JAPANESE_FAMILIES
        .iter()
        .filter(|family| **family != schema::FONT_FAMILY_DEFAULT)
        .map(|family| match (family.is_empty(), packaged_font_label(strategy)) {
            (true, Some(packaged)) => (String::new(), packaged),
            _ => ((*family).to_string(), font_family_label(family)),
        })
        .collect();
    let trimmed = current_family.trim();
    if !trimmed.is_empty() && !options.iter().any(|(v, _)| v == trimmed) {
        options.push((trimmed.to_string(), tr!(text::CURRENT_VALUE, value = trimmed).to_string()));
    }
    options
}

/// The name of a preset font family in the list of choices. A family without a note is shown
/// by its own name, which is the same in every language.
fn font_family_label(family: &str) -> String {
    let key = match family {
        "" => text::fonts::DEFAULT,
        "Yu Gothic UI" => text::fonts::YU_GOTHIC_UI,
        "BIZ UDGothic" => text::fonts::BIZ_UDGOTHIC,
        "Meiryo" => text::fonts::MEIRYO,
        _ => return family.to_string(),
    };
    key.to_string()
}

/// Additional UI-level sensitive keys redacted alongside `astarot_core::config::secrets::SECRET_SETTINGS`.
const EXTRA_SENSITIVE_KEYS: &[&str] = &[
    "WEBSOCKET_AUTH_TOKEN",
    "OCR_PORTAL_RESTORE_TOKEN",
];

fn is_sensitive_key(key: &str) -> bool {
    SECRET_SETTINGS.contains(&key) || EXTRA_SENSITIVE_KEYS.contains(&key)
}

pub(super) fn format_config_value(key: &str, value: &Value) -> String {
    if is_sensitive_key(key) {
        return "<redacted>".to_string();
    }
    let raw = match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => format!("\"{s}\""),
        Value::Array(arr) => format!("[{} items]", arr.len()),
        Value::Object(map) => format!("{{{} keys}}", map.len()),
    };
    const MAX_CHARS: usize = 80;
    if raw.chars().count() > MAX_CHARS {
        let truncated: String = raw.chars().take(MAX_CHARS).collect();
        format!("{truncated}…")
    } else {
        raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_of_the_size_slider_never_goes_back_past_where_it_was() {
        // Up: the next step above the old size, also for a move smaller than a step.
        assert_eq!(onto_ui_scaling_steps(115, 116), 120);
        assert_eq!(onto_ui_scaling_steps(115, 125), 120);
        assert_eq!(onto_ui_scaling_steps(115, 157), 150);
        assert_eq!(onto_ui_scaling_steps(111, 119), 120);
        // Down: the next step below it.
        assert_eq!(onto_ui_scaling_steps(115, 114), 110);
        assert_eq!(onto_ui_scaling_steps(115, 105), 110);
        assert_eq!(onto_ui_scaling_steps(119, 111), 110);
        assert_eq!(onto_ui_scaling_steps(115, 63), 70);
        // On a step already: as it is.
        assert_eq!((onto_ui_scaling_steps(120, 130), onto_ui_scaling_steps(120, 110)), (130, 110));
        for (old, new) in [(115, 116), (115, 114), (41, 49), (199, 191)] {
            let moved = onto_ui_scaling_steps(old, new);
            assert_eq!(moved % UI_SCALING_STEP, 0);
            assert_eq!(moved > old, new > old, "{old} -> {new} gave {moved}");
        }
    }

    #[test]
    fn devices_and_precisions_are_named_as_the_tauri_app_names_them() {
        let _language = astarot_i18n::testing::use_language("ja");
        let device = |name: &str, kind: &str, index: u32, restart: bool| ComputeDevice {
            device_name: name.to_string(),
            device: kind.to_string(),
            device_index: index,
            restart_required: restart,
            ..ComputeDevice::cpu()
        };
        let devices = [
            device("cpu", "cpu", 0, false),
            device("NVIDIA GPU (CUDA)", "cuda", 0, false),
            device("NVIDIA GPU (CUDA)", "cuda", 1, true),
        ];
        let labels: Vec<String> = compute_device_options(&devices).into_iter().map(|(_, label)| label).collect();
        // The processor is "CPU"; two devices of one name are numbered; a device that waits for
        // a restart says so. Never the engine's own identifiers.
        assert_eq!(labels, ["CPU", "NVIDIA GPU (CUDA):0", "NVIDIA GPU (CUDA):1（再起動後に使えます）"]);

        let types = |list: &[&str], current: &str| -> Vec<(String, String)> {
            build_compute_type_options(&list.iter().map(|t| (*t).to_string()).collect::<Vec<_>>(), current)
        };
        let pair = |id: &str, label: &str| (id.to_string(), label.to_string());
        // From the smallest to the most precise, whatever order the device lists them in.
        assert_eq!(
            types(&["float32", "auto", "float16", "int8"], "auto"),
            [
                pair("auto", "自動"),
                pair("int8", "int8（精度が悪く、処理は早い）"),
                pair("float16", "float16"),
                pair("float32", "float32（精度が良く、処理は遅い）"),
            ]
        );
        assert_eq!(types(&[], ""), [pair("auto", "自動")]);
        // A saved precision the device does not list is kept, marked.
        assert_eq!(types(&["auto"], "int8"), [pair("auto", "自動"), pair("int8", "int8（現在の設定）")]);
    }
}
