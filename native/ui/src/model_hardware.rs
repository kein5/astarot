//! Whether a model of the download catalog looks too heavy for this PC (#405).
//!
//! The rules are the shipping app's (`modelHardwareWarning.ts`, `modelHardwareAdvice.ts`). It is
//! a guide only: the warning is said on the model's row and in its review, and nothing stops the
//! user from downloading or using the model.
//!
//! - It reads what the hardware probe measured (`/get/data/model_download_hardware`): the
//!   devices speech.cpp reports, with their memory. Nothing measured, nothing said: a PC that was
//!   not measured is never shown as too weak.
//! - A model's memory is the most of what its card says (`profile.memory_bytes`) and what was
//!   measured of it (`guidance`). A model without a figure (RVC) gets no warning of memory.
//! - The memory, with a 25% allowance, is compared with the device's total once the share of
//!   what runs next to it is kept back: the OS and VRChat on the RAM, VRChat on a GPU.
//! - A model too slow on a CPU warns where no GPU is used: none was found, or the engine is set
//!   to run on the CPU.
//! - The local translation runs where its own setting says, not where the speech engine does.

use serde_json::Value;

const GIB: u64 = 1024 * 1024 * 1024;
/// The RAM the OS and VRChat use while a model runs on the CPU (decided 2026-11-19, reviewed
/// 2026-11-20; `docs/internals/model-downloads.md` has the sources).
pub const RAM_RESERVE: u64 = (5 + 8) * GIB;
/// VRChat's share of the GPU's memory (decided 2026-11-20).
pub const GPU_RESERVE: u64 = 4 * GIB;
/// The CPU marks of a model that a CPU does not run at a usable speed.
const SLOW_ON_CPU: [&str; 2] = ["impractical", "slow"];
/// The engine's device choices; anything else names one device.
const DEVICE_CHOICES: [&str; 3] = ["auto", "cpu", "gpu"];
/// The largest integer JavaScript holds exactly: the probe's memory figures stay below it.
const SAFE_INTEGER: u64 = (1 << 53) - 1;

/// One device the probe reported. A memory it could not report is none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub description: String,
    /// `cpu`, `gpu` or `igpu`.
    pub kind: String,
    pub memory_total: Option<u64>,
}

/// What the probe measured: its devices once it is `ready`, else nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hardware {
    /// `unknown` until asked, then `probing`, `ready`, `failed` or `closed`.
    pub phase: String,
    pub devices: Vec<Device>,
}

impl Hardware {
    /// The probe's answer, as the core sends it.
    pub fn parse(value: &Value) -> Self {
        let devices = value
            .get("devices")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| {
                        Some(Device {
                            name: row.get("name").and_then(Value::as_str).unwrap_or_default().to_owned(),
                            description: row.get("description").and_then(Value::as_str).unwrap_or_default().to_owned(),
                            kind: row.get("kind")?.as_str()?.to_owned(),
                            memory_total: row.get("memory_total").and_then(Value::as_u64),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self { phase: value.get("phase").and_then(Value::as_str).unwrap_or("unknown").to_owned(), devices }
    }

    pub fn is_ready(&self) -> bool {
        self.phase == "ready"
    }
}

/// What a model's card and its measurement say of what it needs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Needs {
    /// The peak memory the card names (`profile.memory_bytes`).
    pub memory_bytes: Option<u64>,
    /// How a CPU and a GPU run it (`profile.cpu`, `profile.gpu`).
    pub cpu: Option<String>,
    pub gpu: Option<String>,
    /// The measured memory (`guidance.reference_memory_bytes`).
    pub reference_memory_bytes: Option<u64>,
    /// The peak sampled by a check that passed (`guidance.validation.sampled_peak_bytes`).
    pub sampled_peak_bytes: Option<u64>,
}

impl Needs {
    /// A catalog row's `profile` and `guidance`.
    pub fn parse(model: &Value) -> Self {
        let profile = model.get("profile").filter(|profile| profile.is_object());
        let guidance = model.get("guidance").filter(|guidance| guidance.is_object());
        let text = |value: Option<&Value>| value.and_then(Value::as_str).map(str::to_owned);
        let validation = guidance.and_then(|guidance| guidance.get("validation"));
        let passed = validation.and_then(|validation| validation.get("state")).and_then(Value::as_str) == Some("passed");
        Self {
            memory_bytes: profile.and_then(|profile| profile.get("memory_bytes")).and_then(Value::as_u64),
            cpu: text(profile.and_then(|profile| profile.get("cpu"))),
            gpu: text(profile.and_then(|profile| profile.get("gpu"))),
            reference_memory_bytes: guidance.and_then(|guidance| guidance.get("reference_memory_bytes")).and_then(Value::as_u64),
            sampled_peak_bytes: passed.then(|| validation.and_then(|validation| validation.get("sampled_peak_bytes")).and_then(Value::as_u64)).flatten(),
        }
    }

    /// The memory the model is said to use: the most of its figures, or none without one.
    pub fn required_memory(&self) -> Option<u64> {
        [self.memory_bytes, self.reference_memory_bytes, self.sampled_peak_bytes].into_iter().flatten().filter(|bytes| positive(*bytes)).max()
    }
}

fn positive(value: u64) -> bool {
    value > 0 && value <= SAFE_INTEGER
}

/// Why a model may be too heavy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Its memory leaves little room on the device.
    LowMemory,
    /// It is too slow on a CPU and no GPU was found.
    NoGpu,
    /// It is too slow on a CPU and the engine is set to run on the CPU.
    CpuSetting,
}

/// A model that may be too heavy, and the figures its words name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub reason: Reason,
    pub required: Option<u64>,
    /// The device's total memory, and what is kept back on it.
    pub available: Option<u64>,
    pub reserve: Option<u64>,
    /// Whether the device compared is the CPU's RAM.
    pub on_cpu: bool,
}

/// A separate GPU the engine may take for `auto` and `gpu`, as the server runner picks one
/// (`native/server-runner/src/devices.rs`, `preferred_gpu`): a Vulkan device of this PC that
/// computes, not a software rasterizer or Vulkan mapped onto Direct3D 12.
fn computes(device: &Device) -> bool {
    let named = device
        .name
        .strip_prefix("Vulkan")
        .is_some_and(|digits| (1..=2).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit()));
    let description = device.description.to_ascii_lowercase();
    let not_computing = ["llvmpipe", "lavapipe", "swiftshader", "direct3d 12", "direct3d12", "microsoft basic"].iter().any(|name| description.contains(name));
    device.kind == "gpu" && named && !not_computing
}

fn is_gpu(device: &Device) -> bool {
    device.kind == "gpu" || device.kind == "igpu"
}

/// The GPU the speech engine runs on with `device_mode`, or none on the CPU: the GPU the
/// settings name, else the separate GPU with the most memory, the first of equals. An
/// integrated GPU is never chosen for `auto` and `gpu`.
pub fn engine_gpu<'a>(hardware: &'a Hardware, device_mode: &str) -> Option<&'a Device> {
    if device_mode == "cpu" {
        return None;
    }
    if !DEVICE_CHOICES.contains(&device_mode)
        && let Some(named) = hardware.devices.iter().find(|device| device.name == device_mode)
    {
        return is_gpu(named).then_some(named);
    }
    let memory = |device: &Device| device.memory_total.filter(|total| positive(*total)).unwrap_or(0);
    let mut best: Option<&Device> = None;
    for device in hardware.devices.iter().filter(|device| computes(device)) {
        if best.is_none_or(|best| memory(device) > memory(best)) {
            best = Some(device);
        }
    }
    best
}

/// The device the local translation runs on, as `device_mode` names it: `cpu` for the CPU (also
/// while its setting has not arrived), else the probe's name of the GPU its provider uses. None
/// when that GPU is not among the probe's devices: then nothing is compared.
pub fn translation_device_mode(setting: &Value, hardware: &Hardware) -> Option<String> {
    let provider = setting.get("device").and_then(Value::as_str).filter(|provider| !provider.is_empty());
    let Some(provider) = provider.filter(|provider| *provider != "cpu") else { return Some("cpu".to_owned()) };
    // A provider that may run on the CPU or on a GPU: the probe cannot tell which.
    if !hardware.is_ready() || provider == "openvino" {
        return None;
    }
    let index = setting.get("device_index").and_then(Value::as_i64).unwrap_or(0);
    // The GPUs a provider counts, by the probe's description; the others count every GPU.
    let vendor: Option<&[&str]> = match provider {
        "cuda" | "tensorrt" => Some(&["nvidia"]),
        "migraphx" => Some(&["amd", "radeon"]),
        _ => None,
    };
    let counted = |device: &&Device| {
        is_gpu(device)
            && vendor.is_none_or(|names| {
                let description = device.description.to_lowercase();
                names.iter().any(|name| description.contains(name))
            })
    };
    let index = usize::try_from(index).ok()?;
    hardware.devices.iter().filter(counted).nth(index).map(|device| device.name.clone())
}

/// Whether `needs` looks too heavy for the PC `hardware` measured, run on `device_mode` (`auto`,
/// `cpu`, `gpu`, or a device's name).
pub fn warning(needs: &Needs, hardware: &Hardware, device_mode: &str) -> Option<Warning> {
    if !hardware.is_ready() {
        return None;
    }
    let named = (!DEVICE_CHOICES.contains(&device_mode)).then(|| hardware.devices.iter().find(|device| device.name == device_mode)).flatten();
    let gpu = engine_gpu(hardware, device_mode);
    let required = needs.required_memory();
    let Some(gpu) = gpu else {
        if needs.gpu.as_deref() == Some("recommended") && needs.cpu.as_deref().is_some_and(|cpu| SLOW_ON_CPU.contains(&cpu)) {
            let set_to_cpu = device_mode == "cpu" || named.is_some_and(|device| device.kind == "cpu");
            let reason = if set_to_cpu { Reason::CpuSetting } else { Reason::NoGpu };
            return Some(Warning { reason, required, available: None, reserve: None, on_cpu: true });
        }
        let devices: Vec<&Device> = match named {
            Some(device) => vec![device],
            None => hardware.devices.iter().collect(),
        };
        let cpu = devices.into_iter().find(|device| device.kind == "cpu" && device.memory_total.is_some_and(positive))?;
        let (total, required) = (cpu.memory_total?, required?);
        return (heavier(required) + RAM_RESERVE as f64 > total as f64)
            .then_some(Warning { reason: Reason::LowMemory, required: Some(required), available: Some(total), reserve: Some(RAM_RESERVE), on_cpu: true });
    };
    // GPU memories are never added together.
    let (required, total) = (required?, gpu.memory_total.filter(|total| positive(*total))?);
    (heavier(required) + GPU_RESERVE as f64 > total as f64)
        .then_some(Warning { reason: Reason::LowMemory, required: Some(required), available: Some(total), reserve: Some(GPU_RESERVE), on_cpu: false })
}

/// Whether `hardware` has completed measurement with enough memory data to confirm `needs` fits
/// this PC without triggering any [`warning`].
pub fn fits(needs: &Needs, hardware: &Hardware, device_mode: &str) -> bool {
    if !hardware.is_ready() || warning(needs, hardware, device_mode).is_some() {
        return false;
    }
    let Some(_) = needs.required_memory() else {
        return false;
    };
    if let Some(gpu) = engine_gpu(hardware, device_mode) {
        return gpu.memory_total.is_some_and(positive);
    }
    let named = (!DEVICE_CHOICES.contains(&device_mode))
        .then(|| hardware.devices.iter().find(|device| device.name == device_mode))
        .flatten();
    match named {
        Some(device) => device.kind == "cpu" && device.memory_total.is_some_and(positive),
        None => hardware
            .devices
            .iter()
            .any(|device| device.kind == "cpu" && device.memory_total.is_some_and(positive)),
    }
}

/// Include VRChat once and the allowance for each concurrent model.
pub(crate) fn gpu_has_room<'a>(hardware: &Hardware, mode: &str, needs: impl Iterator<Item = &'a Needs>) -> bool {
    if !hardware.is_ready() { return false; }
    let Some(total) = engine_gpu(hardware, mode).filter(|gpu| gpu.kind == "gpu")
        .and_then(|gpu| gpu.memory_total).filter(|total| positive(*total)) else { return false };
    let mut required = GPU_RESERVE as f64;
    for model in needs {
        let Some(bytes) = model.required_memory() else { return false };
        required += heavier(bytes);
    }
    required <= total as f64
}

fn heavier(required: u64) -> f64 {
    required as f64 * 1.25
}

/// A memory in GiB, as the shipping app writes it.
pub fn gib(bytes: u64) -> String {
    format!("{:.2} GiB", bytes as f64 / GIB as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hardware(devices: Value) -> Hardware {
        Hardware::parse(&json!({ "phase": "ready", "devices": devices }))
    }

    fn needs(memory: u64) -> Needs {
        Needs { memory_bytes: Some(memory), ..Needs::default() }
    }

    #[test]
    fn nothing_measured_says_nothing() {
        let unknown = Hardware::parse(&json!({ "phase": "probing", "devices": [] }));
        assert_eq!(warning(&needs(40 * GIB), &unknown, "auto"), None);
        assert_eq!(warning(&needs(40 * GIB), &Hardware::default(), "auto"), None);
    }

    #[test]
    fn a_gpu_keeps_vrchats_share_back() {
        let gpu = hardware(json!([
            { "name": "Vulkan0", "description": "NVIDIA", "kind": "gpu", "memory_total": 8 * GIB, "memory_free": 6 * GIB },
            { "name": "CPU", "description": "CPU", "kind": "cpu", "memory_total": 32 * GIB },
        ]));
        // 3 GiB × 1.25 + 4 GiB = 7.75 GiB: it fits in 8.
        assert_eq!(warning(&needs(3 * GIB), &gpu, "auto"), None);
        // 4 GiB × 1.25 + 4 GiB = 9 GiB: it does not.
        let heavy = warning(&needs(4 * GIB), &gpu, "auto").expect("a warning");
        assert_eq!(heavy, Warning { reason: Reason::LowMemory, required: Some(4 * GIB), available: Some(8 * GIB), reserve: Some(GPU_RESERVE), on_cpu: false });
        // Set to the CPU: the RAM is compared, with the OS and VRChat kept back.
        assert_eq!(warning(&needs(4 * GIB), &gpu, "cpu"), None, "4 × 1.25 + 13 = 18 GiB fits in 32");
        let on_cpu = warning(&needs(16 * GIB), &gpu, "cpu").expect("a warning");
        assert!(on_cpu.on_cpu);
        assert_eq!(on_cpu.reserve, Some(RAM_RESERVE));
    }

    #[test]
    fn a_model_slow_on_a_cpu_warns_where_no_gpu_is_used() {
        let slow = Needs { cpu: Some("slow".into()), gpu: Some("recommended".into()), ..Needs::default() };
        let cpu_only = hardware(json!([{ "name": "CPU", "description": "CPU", "kind": "cpu", "memory_total": 16 * GIB }]));
        assert_eq!(warning(&slow, &cpu_only, "auto").map(|warning| warning.reason), Some(Reason::NoGpu));
        let with_gpu = hardware(json!([{ "name": "Vulkan0", "description": "AMD", "kind": "gpu", "memory_total": 16 * GIB }]));
        assert_eq!(warning(&slow, &with_gpu, "auto"), None, "no figure, and a GPU runs it");
        assert_eq!(warning(&slow, &with_gpu, "cpu").map(|warning| warning.reason), Some(Reason::CpuSetting));
        // An integrated GPU is never chosen for `auto`: the model runs on the CPU.
        let integrated = hardware(json!([{ "name": "Vulkan0", "description": "Intel", "kind": "igpu", "memory_total": 16 * GIB }]));
        assert_eq!(warning(&slow, &integrated, "auto").map(|warning| warning.reason), Some(Reason::NoGpu));
    }

    #[test]
    fn the_memory_is_the_most_of_the_figures() {
        let model = json!({
            "profile": { "memory_bytes": GIB, "cpu": "ok", "gpu": "optional" },
            "guidance": { "reference_memory_bytes": 2 * GIB, "validation": { "state": "passed", "sampled_peak_bytes": 3 * GIB } },
        });
        assert_eq!(Needs::parse(&model).required_memory(), Some(3 * GIB));
        let unchecked = json!({ "guidance": { "reference_memory_bytes": null, "validation": { "state": "pending", "sampled_peak_bytes": 3 * GIB } } });
        assert_eq!(Needs::parse(&unchecked).required_memory(), None, "a check that did not pass is not taken");
    }

    #[test]
    fn the_translation_runs_where_its_own_setting_says() {
        let pc = hardware(json!([
            { "name": "Vulkan0", "description": "Intel UHD", "kind": "igpu", "memory_total": 16 * GIB },
            { "name": "Vulkan1", "description": "NVIDIA GeForce", "kind": "gpu", "memory_total": 8 * GIB },
        ]));
        assert_eq!(translation_device_mode(&json!(""), &pc).as_deref(), Some("cpu"));
        assert_eq!(translation_device_mode(&json!({ "device": "cpu" }), &pc).as_deref(), Some("cpu"));
        assert_eq!(translation_device_mode(&json!({ "device": "cuda", "device_index": 0 }), &pc).as_deref(), Some("Vulkan1"), "CUDA counts NVIDIA's GPUs");
        assert_eq!(translation_device_mode(&json!({ "device": "directml", "device_index": 1 }), &pc).as_deref(), Some("Vulkan1"));
        assert_eq!(translation_device_mode(&json!({ "device": "directml", "device_index": 5 }), &pc), None, "not among the devices");
        assert_eq!(translation_device_mode(&json!({ "device": "openvino" }), &pc), None);
    }

    #[test]
    fn auto_does_not_take_a_gpu_the_engine_would_not_compute_on() {
        // Vulkan mapped onto Direct3D 12: the engine runs "auto" on the CPU there.
        let layered = hardware(json!([{ "name": "Vulkan1", "description": "Microsoft Direct3D12 (NVIDIA GeForce RTX 3060 Ti)", "kind": "gpu", "memory_total": 8 * GIB }]));
        assert_eq!(engine_gpu(&layered, "auto"), None);
        assert_eq!(engine_gpu(&layered, "gpu"), None);
        // An ordinary separate GPU is still taken.
        let separate = hardware(json!([{ "name": "Vulkan0", "description": "NVIDIA GeForce RTX 3060 Ti", "kind": "gpu", "memory_total": 8 * GIB }]));
        assert_eq!(engine_gpu(&separate, "auto").map(|device| device.name.as_str()), Some("Vulkan0"));
    }

    #[test]
    fn a_memory_reads_in_gib() {
        assert_eq!(gib(4 * GIB), "4.00 GiB");
        assert_eq!(gib(GIB / 2), "0.50 GiB");
    }
}
