//! Safe mode's resource gate (#1971): while safe mode is on, a main switch that is off cannot be
//! turned on when the memory it is predicted to use, added to what the switches already on are
//! predicted to use, would pass the budget line. The switch is greyed out through
//! `/get/data/feature_readiness` ([`super::readiness`]) with the predicted total and the line.
//!
//! - **The line** (#1925) is the memory's size less a fixed deduction for VRChat and the rest of
//!   the PC: `RESOURCE_BUDGET_DEDUCTION_GIB`, 4 GiB by default. It is drawn for the GPU memory
//!   (VRAM) of the separate GPU with the most memory, the one the bundled servers choose for
//!   `auto`, and for the main memory (RAM). The sizes are read once per run, on a thread of its
//!   own, from the OS ([`native_machine`]); no speech.cpp is started for them.
//! - **The predictions** are the steady maxima measured on 2026-12-06 for each model, after the
//!   first speech and the warm-up ([`Load`]): RAM and VRAM add up within a few percent, so the
//!   switches' loads are summed. A load that is not measured counts as nothing, so the total is
//!   a lower bound: what is not known never greys a switch out.
//! - **Only the turning on is held.** A switch that is on stays on whatever the total, and a
//!   switch adds to the check only the memory it would use itself: one that uses no VRAM is
//!   never held for the VRAM. Turning safe mode off lifts the hold at once.

use super::Core;
use crate::config::keys;
use crate::voice_settings::{DirectMode, DirectSettings, RealtimeAsrSettings};
use astarot_speech_server::Profile;
use astarot_speech_server::settings::Settings as SpeechServerSettings;
use astarot_tts::settings::VoiceSettings;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use super::readiness::Feature;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// A GPU with less memory of its own than this is integrated: it works in the main memory, and
/// the bundled servers never choose it for `auto` (as the flow panel tells them apart, #448).
const INTEGRATED_BELOW: u64 = GIB;

/// Memory a feature is predicted to use, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Load {
    pub vram: u64,
    pub ram: u64,
}

impl Load {
    const fn mib(vram: u64, ram: u64) -> Self {
        Self { vram: vram * MIB, ram: ram * MIB }
    }

    fn add(self, other: Load) -> Self {
        Self { vram: self.vram.saturating_add(other.vram), ram: self.ram.saturating_add(other.ram) }
    }

    /// The load where its VRAM is not on the GPU of the line: run on the CPU or an integrated
    /// GPU, which works in the main memory, the model is held there.
    fn in_ram(self) -> Self {
        Self { vram: 0, ram: self.vram.saturating_add(self.ram) }
    }
}

// The measurements of 2026-12-06 (0.8.0, Windows 11, RTX 3060 Ti 8 GiB, speech.cpp Vulkan) and
// of the RVC worker: the increase over the app with every feature off, at its steady maximum
// after the first speech or the warm-up (#1925). Measured on one PC: guidance, not a guarantee.

/// Speech recognition on the bundled speech.cpp server, by the catalog id of its model, with its
/// voice activity model. Mic input and Listening share the one server.
const ASR_LOADS: [(&str, Load); 2] = [("qwen3-asr-06b-q8", Load::mib(1007, 168)), ("reazonspeech-v2-q8", Load::mib(715, 127))];
/// Text to speech on the bundled speech.cpp server, by the catalog id of its model: Irodori-TTS
/// v4.1 F16 at the end of its low-latency standby (3,055 MiB; 2,211 MiB without the standby
/// before the first speech).
const TTS_LOADS: [(&str, Load); 1] = [("irodori-v41-f16", Load::mib(3055, 190))];
/// The in-app VOICEVOX after its first speech (DirectML).
const VOICEVOX_IN_APP: Load = Load::mib(162, 142);
/// The RVC worker, by its execution provider. Automatic is counted as DirectML, the smaller.
const RVC_DIRECTML: Load = Load::mib(1033, 285);
const RVC_CUDA: Load = Load::mib(1341, 1019);
/// The local translation on the CPU, by the model's weight name in the settings.
const TRANSLATION_LOADS: [(&str, Load); 2] =
    [("nllb-200-distilled-600M-ct2-int8", Load::mib(0, 853)), ("m2m100_418M-ct2-int8", Load::mib(0, 674))];
/// Chat reading with the PP-OCRv6 small models, on the CPU.
const CHAT_READING: Load = Load::mib(0, 56);

/// The memory a held switch would pass the line of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Resource {
    Vram,
    Ram,
}

/// Why a switch is held: the memory, the predicted total with the switch on, and the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct OverBudget {
    pub resource: Resource,
    pub predicted_bytes: u64,
    pub limit_bytes: u64,
}

/// The sizes of this PC's memories; `None` where they are not known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Machine {
    /// The VRAM of the separate GPU with the most memory; `None` without one.
    pub gpu: Option<u64>,
    pub ram: Option<u64>,
}

impl Machine {
    /// From the GPUs' own memory sizes and the main memory's: an integrated GPU is not the line's.
    pub fn from_sizes(gpus: impl IntoIterator<Item = Option<u64>>, ram: Option<u64>) -> Self {
        let gpu = gpus.into_iter().flatten().filter(|total| *total >= INTEGRATED_BELOW).max();
        Self { gpu, ram: ram.filter(|size| *size > 0) }
    }
}

/// This PC's sizes: the GPUs' from the reading the flow panel makes (DXGI on Windows; the
/// drivers on Linux), the main memory's from the OS. What cannot be read is `None`.
pub fn native_machine() -> Machine {
    let gpus = (crate::gpu_memory::native_reader())().unwrap_or_default();
    Machine::from_sizes(gpus.iter().map(|gpu| gpu.total), total_ram())
}

#[cfg(windows)]
fn total_ram() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `status` is a MEMORYSTATUSEX with its length set, as the call requires.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.ullTotalPhys)
}

#[cfg(target_os = "linux")]
fn total_ram() -> Option<u64> {
    meminfo_total(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn total_ram() -> Option<u64> {
    None
}

/// `MemTotal` of `/proc/meminfo`, which is in KiB.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn meminfo_total(text: &str) -> Option<u64> {
    let line = text.lines().find(|line| line.starts_with("MemTotal:"))?;
    let mut words = line.split_whitespace().skip(1);
    let kib: u64 = words.next()?.parse().ok()?;
    (words.next() == Some("kB")).then_some(kib.checked_mul(1024)?)
}

/// Where a feature's model runs, as the line sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// On the GPU of the line.
    Gpu,
    /// On the CPU: the main memory.
    Ram,
}

/// What the gate reads: the line, and for each switch whether it is on and what it would use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Budget {
    /// The VRAM line; `None` without a separate GPU or a known size.
    pub vram_limit: Option<u64>,
    /// The RAM line; `None` without a known size.
    pub ram_limit: Option<u64>,
    /// Each switch of [`Feature::ALL`], in its order.
    pub switches: [Switch; 6],
    /// Mic input and Listening share no recognition server: Listening has a model of its own
    /// (#1242), on a server of its own, or only one of them uses the bundled server (a cloud
    /// engine with the VAD of one recorder on). They share one, counted once, otherwise.
    pub recognition_apart: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Switch {
    pub on: bool,
    pub load: Load,
}

impl Budget {
    /// The line from the sizes and the deduction: each size less the deduction, nothing below 0.
    pub fn limits(machine: Machine, deduction_gib: i64) -> (Option<u64>, Option<u64>) {
        let deduction = u64::try_from(deduction_gib).unwrap_or(0).saturating_mul(GIB);
        (machine.gpu.map(|size| size.saturating_sub(deduction)), machine.ram.map(|size| size.saturating_sub(deduction)))
    }

    fn index(feature: Feature) -> usize {
        Feature::ALL.iter().position(|each| *each == feature).expect("every feature is listed")
    }

    fn switch(&self, feature: Feature) -> Switch {
        self.switches[Self::index(feature)]
    }

    /// Whether `feature` shares the recognition server with the other recognition switch.
    fn shares(&self, feature: Feature) -> bool {
        !self.recognition_apart && shares_recognition(feature)
    }

    /// What the switches on use: Mic input and Listening share one server, counted once, unless
    /// Listening has its own.
    fn in_use(&self) -> Load {
        let mut total = Load::default();
        let mut recognition = false;
        for feature in Feature::ALL {
            let switch = self.switch(feature);
            if !switch.on {
                continue;
            }
            if self.shares(feature) {
                if recognition {
                    continue;
                }
                recognition = true;
            }
            total = total.add(switch.load);
        }
        total
    }

    /// What turning `feature` on adds: nothing when the server it shares is already on.
    fn added(&self, feature: Feature) -> Load {
        if self.shares(feature) && Feature::ALL.iter().any(|other| *other != feature && self.shares(*other) && self.switch(*other).on) {
            return Load::default();
        }
        self.switch(feature).load
    }
}

fn shares_recognition(feature: Feature) -> bool {
    matches!(feature, Feature::TranscriptionSend | Feature::TranscriptionReceive)
}

/// The rule: each switch that is off and would pass a line, with the first line it passes (VRAM
/// before RAM). A switch passes a line only with memory of its own of that kind.
pub fn over_budget(budget: &Budget) -> BTreeMap<Feature, OverBudget> {
    let in_use = budget.in_use();
    let mut held = BTreeMap::new();
    for feature in Feature::ALL {
        if budget.switch(feature).on {
            continue;
        }
        let added = budget.added(feature);
        let checks = [(Resource::Vram, added.vram, in_use.vram, budget.vram_limit), (Resource::Ram, added.ram, in_use.ram, budget.ram_limit)];
        for (resource, own, used, limit) in checks {
            let Some(limit) = limit else { continue };
            let predicted = used.saturating_add(own);
            if own > 0 && predicted > limit {
                held.insert(feature, OverBudget { resource, predicted_bytes: predicted, limit_bytes: limit });
                break;
            }
        }
    }
    held
}

/// The catalog id of a downloaded model's file: the folder under `downloaded_models` it is in
/// (`downloaded_models/<id>/<revision>/<file>`), when it is one of `known`.
fn catalog_id<'a>(path: &str, known: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let components: Vec<String> = Path::new(path).components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
    known.into_iter().find(|id| components.iter().any(|part| part == id))
}

fn load_of(path: &str, table: &[(&'static str, Load)]) -> Option<Load> {
    let id = catalog_id(path, table.iter().map(|(id, _)| *id))?;
    table.iter().find(|(each, _)| *each == id).map(|(_, load)| *load)
}

/// Where a speech.cpp profile runs: on the CPU when its device says so, else on the separate
/// GPU when there is one (`auto` and `gpu` choose it; a named device is taken to be it, since
/// the OS and speech.cpp name the GPUs differently), else on the CPU.
pub fn speech_placement(device: &str, gpu_present: bool) -> Placement {
    if device == "cpu" || !gpu_present { Placement::Ram } else { Placement::Gpu }
}

fn placed(load: Load, placement: Placement) -> Load {
    match placement {
        Placement::Gpu => load,
        Placement::Ram => load.in_ram(),
    }
}

/// What each switch is predicted to use with the saved settings.
pub struct Settings<'a> {
    pub transcription_engine: &'a Value,
    /// Whether the VAD of Mic input's and of Listening's recorder is on (`MIC_ENABLE_VAD`,
    /// `SPEAKER_ENABLE_VAD`): under a cloud engine it runs on the bundled recognition server.
    pub vad: (bool, bool),
    pub realtime: &'a RealtimeAsrSettings,
    pub speech_servers: &'a SpeechServerSettings,
    pub voice: &'a VoiceSettings,
    /// The roles text to speech reads in (`japanese`, `multilingual`), as its start chooses them
    /// from the modes and the languages: a server of a role it does not read is not started.
    pub tts_roles: &'a [&'static str],
    /// In-app VOICEVOX runs on the GPU (DirectML, Windows) rather than the CPU.
    pub voicevox_on_gpu: bool,
    pub direct: &'a DirectSettings,
    /// The local translation's model on the CPU: the one loaded while translation is on, else
    /// the one the selected tab would load.
    pub local_translation_weight: Option<&'a str>,
}

/// The predicted load of every switch, in the order of [`Feature::ALL`], with or without a
/// separate GPU.
pub fn loads(settings: &Settings<'_>, gpu_present: bool) -> [Load; 6] {
    let speech = |profile: Profile, table: &[(&'static str, Load)]| {
        let profile = settings.speech_servers.profile(profile);
        load_of(&profile.model, table).map_or(Load::default(), |load| placed(load, speech_placement(&profile.device, gpu_present)))
    };
    // A source uses the bundled recognition server when the local engine listens through it, and
    // also under a cloud engine while its recorder's VAD (Silero on that server) is on.
    let local_engine = settings.transcription_engine.as_str() == Some(crate::languages::LOCAL_SPEECH_ENGINE);
    let uses_server = |vad: bool| settings.realtime.bundled() && (local_engine || vad);
    let recognition = if uses_server(settings.vad.0) { speech(Profile::Asr, &ASR_LOADS) } else { Load::default() };
    // Listening with a model of its own runs it on a server of its own, on the `asr` profile's
    // device (#1242).
    let asr = settings.speech_servers.profile(Profile::Asr);
    let listening = if !uses_server(settings.vad.1) {
        Load::default()
    } else if asr.listening_apart() {
        load_of(&asr.listening_model, &ASR_LOADS).map_or(Load::default(), |load| placed(load, speech_placement(&asr.device, gpu_present)))
    } else {
        load_of(&asr.model, &ASR_LOADS).map_or(Load::default(), |load| placed(load, speech_placement(&asr.device, gpu_present)))
    };
    let voice = settings.voice;
    let mut tts = Load::default();
    if settings.tts_roles.contains(&"japanese") {
        if voice.japanese_engine == astarot_tts::settings::SPEECHCPP && voice.japanese_server == "bundled" {
            tts = tts.add(speech(Profile::Japanese, &TTS_LOADS));
        } else if voice.japanese_engine == astarot_tts::settings::VOICEVOX_CORE {
            let on_gpu = settings.voicevox_on_gpu && gpu_present;
            tts = tts.add(placed(VOICEVOX_IN_APP, if on_gpu { Placement::Gpu } else { Placement::Ram }));
        }
    }
    if settings.tts_roles.contains(&"multilingual") && voice.multilingual_server == "bundled" {
        tts = tts.add(speech(Profile::Multilingual, &TTS_LOADS));
    }
    let direct = settings.direct;
    let rvc = if direct.mode == DirectMode::Converted && direct.engine == "rvc" && gpu_present {
        match direct.rvc_device.as_str() {
            // Automatic takes CUDA where it can (the worker's `auto`): counted as CUDA, the
            // larger, so that it is never under the use.
            "cuda" | "auto" | "" => RVC_CUDA,
            "directml" => RVC_DIRECTML,
            // The CPU is refused as too slow; another value is not known.
            _ => Load::default(),
        }
    } else {
        Load::default()
    };
    let translation = settings.local_translation_weight.and_then(|weight| TRANSLATION_LOADS.iter().find(|(name, _)| *name == weight)).map_or(Load::default(), |(_, load)| *load);
    // In the order of Feature::ALL: translation, mic input, listening, chat reading, TTS, RVC.
    [translation, recognition, listening, CHAT_READING, tts, rvc]
}

/// The sizes of this PC's memories, read once per run off the request thread.
#[derive(Default)]
pub(crate) struct Capacity {
    machine: OnceLock<Machine>,
    started: AtomicBool,
}

impl Core {
    /// Starts reading the memories' sizes at the end of the start-up, whether safe mode is on or
    /// not, so that they are known before a switch can be pressed or safe mode is turned on.
    pub(crate) fn start_reading_machine(&self) {
        let _ = self.machine();
    }

    /// The memories' sizes, read on a thread of its own the first time they are asked for; the
    /// switches' answer is sent again once they are there. `None` until then.
    fn machine(&self) -> Option<Machine> {
        let capacity = &self.capacity;
        if capacity.machine.get().is_none() && !capacity.started.swap(true, Ordering::SeqCst) {
            let read = Arc::clone(&self.services().machine_memory);
            let watch = Arc::clone(self.readiness_watch());
            let cell = Arc::clone(capacity);
            let started = std::thread::Builder::new().name("resource_capacity".into()).spawn(move || {
                let machine = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read())).unwrap_or_default();
                let _ = cell.machine.set(machine);
                watch.poke();
            });
            if started.is_err() {
                // No thread: no line this run, and nothing is held.
                let _ = capacity.machine.set(Machine::default());
            }
        }
        capacity.machine.get().copied()
    }

    /// What the gate reads, or `None` while safe mode is off or the sizes are not known yet:
    /// then nothing is held for the memory.
    pub(crate) fn resource_budget(&self) -> Option<Budget> {
        let config = self.config();
        if !config.read(keys::SAFE_MODE) {
            return None;
        }
        let machine = self.machine()?;
        let (vram_limit, ram_limit) = Budget::limits(machine, config.read(keys::RESOURCE_BUDGET_DEDUCTION_GIB));
        if vram_limit.is_none() && ram_limit.is_none() {
            return None;
        }
        let speech_servers = config.read(keys::SPEECH_SERVER_SETTINGS);
        let translation_on = config.read(keys::ENABLE_TRANSLATION);
        let weight = if translation_on {
            // What is loaded counts, whichever translator the selected tab uses now.
            self.local_translation_on_cpu()
        } else {
            // What turning it on loads: the local model, also beside a cloud translator while
            // the local model can be used (`enable_translation`).
            // On the CPU also when the start falls back to a CPU variant for want of a GPU one.
            (self.translation_loads_local() && self.local_translation_starts_on_cpu()).then(|| config.read(keys::CTRANSLATE2_WEIGHT_TYPE))
        };
        let voice = self.voice_budget();
        // Text to speech that is on also holds the voices it loaded for another tab until they
        // are released; one that is off loads the roles its start chooses.
        let mut tts_roles = voice.tts_roles.clone();
        for (role, held) in [("japanese", voice.japanese_held), ("multilingual", voice.multilingual_held)] {
            if voice.tts_on && held && !tts_roles.contains(&role) {
                tts_roles.push(role);
            }
        }
        let settings = Settings {
            transcription_engine: &config.read_json(keys::SELECTED_TRANSCRIPTION_ENGINE),
            vad: (config.read(keys::MIC_ENABLE_VAD), config.read(keys::SPEAKER_ENABLE_VAD)),
            realtime: &config.read(keys::REALTIME_ASR_SETTINGS),
            speech_servers: &speech_servers,
            voice: &config.read(keys::VOICE_SETTINGS),
            tts_roles: &tts_roles,
            voicevox_on_gpu: voice.voicevox_on_gpu,
            direct: &config.read(keys::DIRECT_VOICE_SETTINGS),
            local_translation_weight: weight.as_deref(),
        };
        let loads = loads(&settings, machine.gpu.is_some());
        let (tts_on, rvc_on) = (voice.tts_on, voice.rvc_on);
        let on = [
            translation_on,
            config.read(keys::ENABLE_TRANSCRIPTION_SEND),
            config.read(keys::ENABLE_TRANSCRIPTION_RECEIVE),
            config.read(keys::ENABLE_OCR_CAPTURE),
            tts_on,
            rvc_on,
        ];
        let switches = std::array::from_fn(|index| Switch { on: on[index], load: loads[index] });
        // Both sources use the one bundled server only with the local engine, or under a cloud
        // engine with the VAD of both recorders on, and Listening without a model of its own.
        let local_engine = config.read_json(keys::SELECTED_TRANSCRIPTION_ENGINE).as_str() == Some(crate::languages::LOCAL_SPEECH_ENGINE);
        let both_use_server = local_engine || (config.read(keys::MIC_ENABLE_VAD) && config.read(keys::SPEAKER_ENABLE_VAD));
        let recognition_apart = speech_servers.profile(Profile::Asr).listening_apart() || !both_use_server;
        Some(Budget { vram_limit, ram_limit, switches, recognition_apart })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SettingValue;
    use serde_json::json;

    /// An 8 GiB separate GPU beside an integrated one with 128 MiB of its own, and 32 GiB of RAM.
    fn machine() -> Machine {
        Machine::from_sizes([Some(128 * MIB), Some(8 * GIB), None], Some(32 * GIB))
    }

    fn budget(on: [bool; 6], loads: [Load; 6]) -> Budget {
        let (vram_limit, ram_limit) = Budget::limits(machine(), 3);
        Budget { vram_limit, ram_limit, switches: std::array::from_fn(|i| Switch { on: on[i], load: loads[i] }), recognition_apart: false }
    }

    const ASR: Load = Load::mib(1007, 168);
    const TTS: Load = Load::mib(3055, 190);

    #[test]
    fn the_line_is_each_memory_less_the_deduction() {
        assert_eq!(machine(), Machine { gpu: Some(8 * GIB), ram: Some(32 * GIB) }, "the separate GPU, not the integrated one");
        assert_eq!(Budget::limits(machine(), 3), (Some(5 * GIB), Some(29 * GIB)));
        assert_eq!(Budget::limits(machine(), 0), (Some(8 * GIB), Some(32 * GIB)));
        // The default leaves 4 GiB, as the model warnings keep for VRChat (decided 2026-12-10).
        assert_eq!(crate::config::schema::DEFAULT_BUDGET_DEDUCTION_GIB, 4);
        assert_eq!(Budget::limits(machine(), crate::config::schema::DEFAULT_BUDGET_DEDUCTION_GIB), (Some(4 * GIB), Some(28 * GIB)));
        assert_eq!(Budget::limits(Machine { gpu: Some(2 * GIB), ram: None }, 3), (Some(0), None), "never below 0");
        assert_eq!(Machine::from_sizes([Some(128 * MIB), None], Some(0)), Machine::default(), "no separate GPU and no RAM size: no line");
        assert_eq!(Machine::from_sizes([Some(6 * GIB), Some(12 * GIB)], None).gpu, Some(12 * GIB), "the GPU with the most memory");
    }

    #[test]
    fn the_main_memory_is_read_from_meminfo() {
        assert_eq!(meminfo_total("MemTotal:       32622180 kB\nMemFree:  1 kB\n"), Some(32_622_180 * 1024));
        assert_eq!(meminfo_total("MemFree: 1 kB\n"), None);
        assert_eq!(meminfo_total("MemTotal: lots kB\n"), None);
    }

    #[test]
    fn a_switch_that_would_pass_the_vram_line_is_held_with_the_total_and_the_line() {
        // Recognition and Irodori-TTS on: 4,062 MiB of the 5 GiB line. The voice changer's 1,341
        // MiB (CUDA) passes it; its 1,033 MiB (DirectML) does not.
        let on = [false, true, false, false, true, false];
        let held = over_budget(&budget(on, [Load::default(), ASR, ASR, CHAT_READING, TTS, RVC_CUDA]));
        assert_eq!(held.keys().copied().collect::<Vec<_>>(), [Feature::Rvc]);
        assert_eq!(held[&Feature::Rvc], OverBudget { resource: Resource::Vram, predicted_bytes: (1007 + 3055 + 1341) * MIB, limit_bytes: 5 * GIB });
        assert!(over_budget(&budget(on, [Load::default(), ASR, ASR, CHAT_READING, TTS, RVC_DIRECTML])).is_empty());
    }

    #[test]
    fn a_switch_on_is_never_held_and_one_without_vram_is_not_held_for_it() {
        // Everything heavy is on and already over the line: the switches on stay as they are,
        // and chat reading, which uses no VRAM, can still be turned on.
        let on = [false, true, false, false, true, true];
        let held = over_budget(&budget(on, [Load::default(), ASR, ASR, CHAT_READING, TTS, RVC_CUDA]));
        assert!(held.is_empty(), "{held:?}");
    }

    #[test]
    fn mic_input_and_listening_share_their_server() {
        // Over the line with Mic input on: Listening adds nothing and is not held.
        let heavy = Load::mib(4500, 0);
        let on = [false, true, false, false, false, false];
        let held = over_budget(&budget(on, [Load::default(), ASR, ASR, CHAT_READING, heavy, Load::default()]));
        assert_eq!(held.keys().copied().collect::<Vec<_>>(), [Feature::Tts]);
        // Off together, each adds the server once.
        let held = over_budget(&budget([false, false, false, false, true, false], [Load::default(), ASR, ASR, CHAT_READING, heavy, Load::default()]));
        assert_eq!(held.keys().copied().collect::<Vec<_>>(), [Feature::TranscriptionSend, Feature::TranscriptionReceive]);
        // Listening with a model of its own has a server of its own: it adds its model, and its
        // memory counts while it is on.
        // (Mic input on with 1,007 MiB; Listening's own model of 4,200 MiB passes the 5 GiB line.)
        let apart = Budget { recognition_apart: true, ..budget(on, [Load::default(), ASR, Load::mib(4200, 0), CHAT_READING, heavy, Load::default()]) };
        assert_eq!(over_budget(&apart).keys().copied().collect::<Vec<_>>(), [Feature::TranscriptionReceive, Feature::Tts]);
        let both = Budget { recognition_apart: true, ..budget([false, true, true, false, false, false], [Load::default(), ASR, Load::mib(715, 127), CHAT_READING, Load::mib(3500, 0), Load::default()]) };
        assert_eq!(over_budget(&both)[&Feature::Tts].predicted_bytes, (1007 + 715 + 3500) * MIB, "both servers count");
        // Only Listening uses the server (a cloud engine, the VAD of Listening's recorder on):
        // Mic input's zero is not taken for the server, and Listening's model counts.
        let one = Budget { recognition_apart: true, ..budget([false, true, false, false, true, false], [Load::default(), Load::default(), ASR, CHAT_READING, Load::mib(4200, 0), Load::default()]) };
        assert_eq!(over_budget(&one).keys().copied().collect::<Vec<_>>(), [Feature::TranscriptionReceive], "Listening adds its server");
        let on = Budget { recognition_apart: true, ..budget([false, true, true, false, false, false], [Load::default(), Load::default(), ASR, CHAT_READING, Load::mib(4200, 0), Load::default()]) };
        assert_eq!(over_budget(&on)[&Feature::Tts].predicted_bytes, (1007 + 4200) * MIB);
    }

    #[test]
    fn the_ram_line_holds_a_switch_with_main_memory_only() {
        let (vram_limit, _) = Budget::limits(machine(), 3);
        let small = Budget { vram_limit, ram_limit: Some(MIB * 1000), switches: std::array::from_fn(|i| Switch { on: i == 4, load: [Load::mib(0, 853), ASR, ASR, CHAT_READING, TTS, Load::default()][i] }), recognition_apart: false };
        let held = over_budget(&small);
        assert_eq!(held[&Feature::Translation], OverBudget { resource: Resource::Ram, predicted_bytes: (190 + 853) * MIB, limit_bytes: 1000 * MIB });
        assert_eq!(held.get(&Feature::Ocr), None, "190 + 56 MiB fits");
    }

    #[test]
    fn a_model_runs_where_its_device_says() {
        for device in ["auto", "gpu", "Vulkan1", ""] {
            assert_eq!(speech_placement(device, true), Placement::Gpu, "{device}");
            assert_eq!(speech_placement(device, false), Placement::Ram, "{device}: without a separate GPU, the CPU");
        }
        assert_eq!(speech_placement("cpu", true), Placement::Ram);
    }

    fn speech_servers(profiles: Value) -> SpeechServerSettings {
        astarot_speech_server::settings::normalize_settings(&json!({ "profiles": profiles })).unwrap()
    }

    #[test]
    fn the_loads_follow_the_saved_models_engines_and_devices() {
        let root = if cfg!(windows) { r"C:\Users\u\AppData\Local\ASTAROT\downloaded_models" } else { "/home/u/.local/share/astarot/downloaded_models" };
        let model = |id: &str, file: &str| Path::new(root).join(id).join("9db7da1").join(file).to_string_lossy().into_owned();
        let servers = speech_servers(json!({
            "japanese": { "model": model("irodori-v41-f16", "Irodori-TTS-866M-MF-v4.1-F16.gguf"), "device": "Vulkan1" },
            "asr": { "model": model("qwen3-asr-06b-q8", "Qwen3-ASR-0.6B-Q8_0.gguf"), "vad_model": model("silero-vad-v62", "v.gguf"), "device": "auto" },
        }));
        let realtime = RealtimeAsrSettings::from_stored(&json!({ "server": "bundled" }));
        let voice = VoiceSettings::read_fields(&json!({ "japanese_engine": "speechcpp", "japanese_server": "bundled", "multilingual_server": "external" })).unwrap();
        let direct = DirectSettings::from_stored(&json!({ "mode": "converted", "engine": "rvc", "rvc_runtime": "", "rvc_model": "/m.pth", "rvc_device": "cuda" }));
        let engine = json!("SpeechCpp");
        let settings = Settings {
            transcription_engine: &engine,
            vad: (false, false),
            realtime: &realtime,
            speech_servers: &servers,
            voice: &voice,
            tts_roles: &["japanese"],
            voicevox_on_gpu: true,
            direct: &direct,
            local_translation_weight: Some("nllb-200-distilled-600M-ct2-int8"),
        };
        assert_eq!(loads(&settings, true), [Load::mib(0, 853), ASR, ASR, CHAT_READING, TTS, RVC_CUDA]);
        // Without a separate GPU the speech models are held in the main memory, and the voice
        // changer, refused on the CPU, is not known.
        let cpu_only = loads(&settings, false);
        assert_eq!((cpu_only[1], cpu_only[4], cpu_only[5]), (ASR.in_ram(), TTS.in_ram(), Load::default()));
        // A model that is not measured, a cloud engine and the external servers count as nothing.
        let unmeasured = speech_servers(json!({ "japanese": { "model": model("irodori-v41-q8", "x.gguf") }, "asr": { "model": "/elsewhere/own.gguf" } }));
        let cloud = json!("Deepgram");
        let quiet = loads(&Settings { speech_servers: &unmeasured, transcription_engine: &cloud, local_translation_weight: None, ..settings }, true);
        assert_eq!(quiet[..2], [Load::default(), Load::default()]);
        // Under a cloud engine, a recorder whose VAD is on uses the bundled server and its model.
        let vad = loads(&Settings { transcription_engine: &cloud, vad: (true, false), ..settings }, true);
        assert_eq!(vad[1..3], [ASR, Load::default()]);
        assert_eq!(quiet[4], Load::default());
        let voicevox = VoiceSettings::read_fields(&json!({ "japanese_engine": "voicevox_core", "multilingual_server": "external" })).unwrap();
        assert_eq!(loads(&Settings { voice: &voicevox, ..settings }, true)[4], VOICEVOX_IN_APP);
        // In-app VOICEVOX set to the CPU (or on Linux) is held in the main memory.
        assert_eq!(loads(&Settings { voice: &voicevox, voicevox_on_gpu: false, ..settings }, true)[4], VOICEVOX_IN_APP.in_ram());
        // Text to speech that reads no Japanese starts no Japanese server, and counts none.
        assert_eq!(loads(&Settings { tts_roles: &["multilingual"], ..settings }, true)[4], Load::default());
        assert_eq!(loads(&Settings { tts_roles: &[], ..settings }, true)[4], Load::default());
        // Listening with a model of its own counts that model; one without shares Mic input's.
        let apart = speech_servers(json!({ "asr": {
            "model": model("qwen3-asr-06b-q8", "q.gguf"), "listening_model": model("reazonspeech-v2-q8", "r.gguf"), "vad_model": model("silero-vad-v62", "v.gguf") } }));
        assert_eq!(loads(&Settings { speech_servers: &apart, ..settings }, true)[1..3], [ASR, Load::mib(715, 127)]);
        let same = speech_servers(json!({ "asr": { "model": model("qwen3-asr-06b-q8", "q.gguf"), "listening_model": model("qwen3-asr-06b-q8", "q.gguf") } }));
        assert_eq!(loads(&Settings { speech_servers: &same, ..settings }, true)[1..3], [ASR, ASR]);
        // The voice changer on Automatic is counted as CUDA, the larger; DirectML as itself.
        let automatic = DirectSettings::from_stored(&json!({ "mode": "converted", "engine": "rvc", "rvc_runtime": "", "rvc_model": "/m.pth", "rvc_device": "auto" }));
        assert_eq!(loads(&Settings { direct: &automatic, ..settings }, true)[5], RVC_CUDA);
        let directml = DirectSettings::from_stored(&json!({ "mode": "converted", "engine": "rvc", "rvc_runtime": "", "rvc_model": "/m.pth", "rvc_device": "directml" }));
        assert_eq!(loads(&Settings { direct: &directml, ..settings }, true)[5], RVC_DIRECTML);
    }

    #[test]
    fn a_model_is_found_by_the_folder_it_was_downloaded_to() {
        let path = Path::new("dl").join("qwen3-asr-06b-q8").join("rev").join("Qwen3-ASR-0.6B-Q8_0.gguf");
        assert_eq!(load_of(&path.to_string_lossy(), &ASR_LOADS), Some(ASR));
        assert_eq!(load_of("qwen3-asr-06b-q8.gguf", &ASR_LOADS), None, "a file name alone is not the folder");
        assert_eq!(load_of("", &ASR_LOADS), None);
    }
}
