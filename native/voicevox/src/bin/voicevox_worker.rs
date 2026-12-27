//! `astarot-voicevox-worker`: VOICEVOX CORE in a process of its own (ADR-019).
//!
//! It loads the official C API of `voicevox_core` 0.17.1, the ONNX Runtime built for VOICEVOX
//! and the Open JTalk dictionary from a runtime folder the user set up after consent, and one
//! voice model (VVM). It links none of them, and it never reaches the network.
//!
//! ```text
//! astarot-voicevox-worker --runtime <dir> --model <vvm> --device cpu|gpu [--threads N] [--synthesis parts|whole]
//! astarot-voicevox-worker --measure --runtime <dir> --model <vvm> --device cpu|gpu [--threads N] [--style ID]
//! astarot-voicevox-worker --check --runtime <dir> --device cpu|gpu [--threads N]
//! ```
//!
//! - Without `--measure` or `--check` it answers the requests of `astarot_voicevox::protocol` on
//!   its standard input and output until a quit or the end of its input.
//! - `--measure` renders parts of a fixed text and writes how fast (`measured`), then ends. The
//!   app runs it apart from the worker that reads aloud, and chooses `--synthesis` from it.
//! - `--check` loads the libraries and starts a synthesizer on the device, then ends (the
//!   runtime setup's last step). Exit 3: the GPU route cannot start but the CPU can.
//!
//! The exit code is 0 on success, 1 when it could not start (after a `failed` packet with a
//! fixed code), 2 for invalid arguments.

use std::ffi::{c_char, c_void, CStr, CString, OsString};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::ptr;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Instant;

use libloading::Library;
use serde_json::Value;

use astarot_voicevox::files;
use astarot_voicevox::protocol::{codes, Device, Event, Measured, Ready, Request, Style, Synthesis, Voice, MAX_THREADS};
use astarot_voicevox::synthesis::{measure, serve, Synthesizer};

/// `VoicevoxResultCode`.
type Code = i32;
const OK: Code = 0;
const STYLE_NOT_FOUND: Code = 6;
const MODEL_NOT_FOUND: Code = 7;
const ANALYZE_TEXT: Code = 11;
const INVALID_UTF8: Code = 12;
const ACCELERATION_CPU: i32 = 1;
const ACCELERATION_GPU: i32 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
struct LoadOnnxruntimeOptions {
    filename: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct InitializeOptions {
    acceleration_mode: i32,
    cpu_num_threads: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LoadVoiceModelOptions {
    on_existing: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SynthesisOptions {
    enable_interrogative_upspeak: bool,
}

/// `VoicevoxAudioFeatureSlice`.
#[repr(C)]
#[derive(Clone, Copy)]
struct FeatureSlice {
    audio_feature: *const c_void,
    start_offset: usize,
    end: usize,
    end_is_inclusive: bool,
    clamp: bool,
    allow_start_exceeds_end: bool,
}

/// The functions of the C API the worker calls. 0.17.1 deprecates `voicevox_json_free` and
/// `voicevox_wav_free`; their successors are used.
struct Api {
    _library: Library,
    get_version: unsafe extern "C" fn() -> *const c_char,
    default_onnxruntime_options: unsafe extern "C" fn() -> LoadOnnxruntimeOptions,
    onnxruntime_load_once: unsafe extern "C" fn(LoadOnnxruntimeOptions, *mut *const c_void) -> Code,
    open_jtalk_new: unsafe extern "C" fn(*const c_char, *mut *mut c_void) -> Code,
    open_jtalk_delete: unsafe extern "C" fn(*mut c_void),
    default_initialize_options: unsafe extern "C" fn() -> InitializeOptions,
    synthesizer_new: unsafe extern "C" fn(*const c_void, *const c_void, InitializeOptions, *mut *mut c_void) -> Code,
    synthesizer_delete: unsafe extern "C" fn(*mut c_void),
    is_gpu_mode: unsafe extern "C" fn(*const c_void) -> bool,
    model_open: unsafe extern "C" fn(*const c_char, *mut *mut c_void) -> Code,
    model_metas: unsafe extern "C" fn(*const c_void) -> *mut c_char,
    model_delete: unsafe extern "C" fn(*mut c_void),
    default_load_options: unsafe extern "C" fn() -> LoadVoiceModelOptions,
    load_model: unsafe extern "C" fn(*const c_void, *const c_void, LoadVoiceModelOptions) -> Code,
    audio_query: unsafe extern "C" fn(*const c_void, *const c_char, u32, *mut *mut c_char) -> Code,
    default_synthesis_options: unsafe extern "C" fn() -> SynthesisOptions,
    synthesis: unsafe extern "C" fn(*const c_void, *const c_char, u32, SynthesisOptions, *mut usize, *mut *mut u8) -> Code,
    create_feature: unsafe extern "C" fn(*const c_void, *const c_char, u32, SynthesisOptions, *mut *mut c_void) -> Code,
    feature_len: unsafe extern "C" fn(*const c_void) -> usize,
    feature_slice: unsafe extern "C" fn(*const c_void, usize, usize, bool, bool, bool, *mut FeatureSlice) -> Code,
    render: unsafe extern "C" fn(*const c_void, FeatureSlice, *mut usize, *mut *mut u8) -> Code,
    feature_delete: unsafe extern "C" fn(*mut c_void),
    string_free: unsafe extern "C" fn(*mut c_char),
    bytes_free: unsafe extern "C" fn(*mut u8),
}

impl Api {
    /// # Safety
    /// `path` is the C API of `voicevox_core` 0.17.1, whose functions have these signatures.
    unsafe fn load(path: &Path) -> Result<Self, libloading::Error> {
        unsafe {
            let library = Library::new(path)?;
            macro_rules! symbol {
                ($name:literal) => {
                    *library.get(concat!($name, "\0").as_bytes())?
                };
            }
            Ok(Api {
                get_version: symbol!("voicevox_get_version"),
                default_onnxruntime_options: symbol!("voicevox_make_default_load_onnxruntime_options"),
                onnxruntime_load_once: symbol!("voicevox_onnxruntime_load_once"),
                open_jtalk_new: symbol!("voicevox_open_jtalk_rc_new"),
                open_jtalk_delete: symbol!("voicevox_open_jtalk_rc_delete"),
                default_initialize_options: symbol!("voicevox_make_default_initialize_options"),
                synthesizer_new: symbol!("voicevox_synthesizer_new"),
                synthesizer_delete: symbol!("voicevox_synthesizer_delete"),
                is_gpu_mode: symbol!("voicevox_synthesizer_is_gpu_mode"),
                model_open: symbol!("voicevox_voice_model_file_open"),
                model_metas: symbol!("voicevox_voice_model_file_create_metas_json"),
                model_delete: symbol!("voicevox_voice_model_file_delete"),
                default_load_options: symbol!("voicevox_make_default_load_voice_model_options"),
                load_model: symbol!("voicevox_synthesizer_load_voice_model"),
                audio_query: symbol!("voicevox_synthesizer_create_audio_query"),
                default_synthesis_options: symbol!("voicevox_make_default_synthesis_options"),
                synthesis: symbol!("voicevox_synthesizer_synthesis"),
                create_feature: symbol!("voicevox_synthesizer_create_audio_feature"),
                feature_len: symbol!("voicevox_audio_feature_len"),
                feature_slice: symbol!("voicevox_audio_feature_slice"),
                render: symbol!("voicevox_synthesizer_render"),
                feature_delete: symbol!("voicevox_audio_feature_delete"),
                string_free: symbol!("voicevox_string_free"),
                bytes_free: symbol!("voicevox_bytes_free"),
                _library: library,
            })
        }
    }
}

/// The fixed code of a failed synthesis call.
fn request_code(code: Code) -> &'static str {
    match code {
        STYLE_NOT_FOUND | MODEL_NOT_FOUND => codes::STYLE_MISSING,
        ANALYZE_TEXT | INVALID_UTF8 => codes::TEXT_INVALID,
        _ => codes::SYNTHESIS_FAILED,
    }
}

/// On Windows, the C API's own loads look in the runtime's `lib/` and in System32, and not in
/// the folder of the app: VOICEVOX's DirectML build of ONNX Runtime then takes the operating
/// system's `DirectML.dll` (ADR-019, the decision note), and no library beside the app is loaded
/// in its place.
#[cfg(windows)]
fn limit_library_search(lib: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{AddDllDirectory, SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32, LOAD_LIBRARY_SEARCH_USER_DIRS};
    let wide: Vec<u16> = lib.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: plain calls with a NUL-terminated path that lives through the call.
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_USER_DIRS) != 0 && !AddDllDirectory(wide.as_ptr()).is_null() }
}

#[cfg(not(windows))]
fn limit_library_search(_lib: &Path) -> bool {
    true
}

fn c_path(path: &Path) -> Option<CString> {
    CString::new(path.to_str()?).ok()
}

/// A loaded synthesizer and the dictionary it reads with.
struct Core {
    api: Api,
    open_jtalk: *mut c_void,
    synthesizer: *mut c_void,
    gpu: bool,
    version: String,
    voices: Vec<Voice>,
}

impl Drop for Core {
    fn drop(&mut self) {
        // SAFETY: both were made by this API and are deleted once; the synthesizer first, as it
        // holds the dictionary.
        unsafe {
            (self.api.synthesizer_delete)(self.synthesizer);
            (self.api.open_jtalk_delete)(self.open_jtalk);
        }
    }
}

/// A string the C API made, copied and freed.
unsafe fn take_string(api: &Api, pointer: *mut c_char) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    // SAFETY: the C API returns a NUL-terminated string that this frees once.
    unsafe {
        let text = CStr::from_ptr(pointer).to_str().ok().map(str::to_owned);
        (api.string_free)(pointer);
        text
    }
}

/// Bytes the C API made, copied and freed. An empty answer is a shared pointer, never freed.
unsafe fn take_bytes(api: &Api, pointer: *mut u8, length: usize) -> Vec<u8> {
    if length == 0 || pointer.is_null() {
        return Vec::new();
    }
    // SAFETY: the C API wrote `length` bytes at `pointer`, which this frees once.
    unsafe {
        let bytes = std::slice::from_raw_parts(pointer, length).to_vec();
        (api.bytes_free)(pointer);
        bytes
    }
}

/// The characters of a VVM's metas and their styles that read text (not the singing ones).
fn voices_of(metas: &str) -> Vec<Voice> {
    let Ok(Value::Array(speakers)) = serde_json::from_str::<Value>(metas) else { return Vec::new() };
    let name_ok = |name: &&str| (1..=128).contains(&name.chars().count()) && !name.chars().any(char::is_control);
    speakers
        .iter()
        .filter_map(|speaker| {
            let name = speaker.get("name").and_then(Value::as_str).filter(name_ok)?;
            let speaker_uuid = speaker.get("speaker_uuid").and_then(Value::as_str).filter(|uuid| (1..=64).contains(&uuid.len()) && uuid.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))?;
            let styles: Vec<Style> = speaker
                .get("styles")
                .and_then(Value::as_array)?
                .iter()
                .filter(|style| style.get("type").map_or(Some("talk"), Value::as_str).is_some_and(|kind| matches!(kind, "talk" | "streaming_talk")))
                .filter_map(|style| Some(Style { id: u32::try_from(style.get("id")?.as_u64()?).ok()?, name: style.get("name")?.as_str().filter(name_ok)?.to_owned() }))
                .collect();
            (!styles.is_empty()).then(|| Voice { speaker_uuid: speaker_uuid.to_owned(), name: name.to_owned(), styles })
        })
        .collect()
}

impl Core {
    /// Loads the C API, ONNX Runtime and the dictionary from `runtime`, starts a synthesizer on
    /// `device` and loads `model` when one is given. Each step that fails has its own code.
    fn start(runtime: &Path, device: Device, threads: u16, model: Option<&Path>) -> Result<Core, &'static str> {
        if !files::runtime_complete(runtime) {
            return Err(codes::RUNTIME_INCOMPLETE);
        }
        let lib = runtime.join(files::LIB);
        if !limit_library_search(&lib) {
            return Err(codes::LIBRARY_FAILED);
        }
        // SAFETY: the setup checked the file's size and SHA-256 against the pinned C API 0.17.1.
        let api = unsafe { Api::load(&lib.join(files::core_library())) }.map_err(|_| codes::LIBRARY_FAILED)?;
        let onnxruntime_path = c_path(&lib.join(files::onnxruntime_library())).ok_or(codes::ONNXRUNTIME_FAILED)?;
        let dictionary = c_path(&lib).ok_or(codes::DICTIONARY_FAILED)?;
        // SAFETY: calls into the C API as its header documents them, with valid pointers that
        // live through each call; every object made is freed by `Core`'s drop.
        unsafe {
            let version = CStr::from_ptr((api.get_version)()).to_str().unwrap_or("").to_owned();
            let mut options = (api.default_onnxruntime_options)();
            options.filename = onnxruntime_path.as_ptr();
            let mut onnxruntime = ptr::null();
            if (api.onnxruntime_load_once)(options, &mut onnxruntime) != OK {
                return Err(codes::ONNXRUNTIME_FAILED);
            }
            let mut open_jtalk = ptr::null_mut();
            if (api.open_jtalk_new)(dictionary.as_ptr(), &mut open_jtalk) != OK {
                return Err(codes::DICTIONARY_FAILED);
            }
            let mut initialize = (api.default_initialize_options)();
            initialize.acceleration_mode = if device == Device::Gpu { ACCELERATION_GPU } else { ACCELERATION_CPU };
            initialize.cpu_num_threads = threads;
            let mut synthesizer = ptr::null_mut();
            if (api.synthesizer_new)(onnxruntime, open_jtalk, initialize, &mut synthesizer) != OK {
                (api.open_jtalk_delete)(open_jtalk);
                return Err(if device == Device::Gpu { codes::GPU_UNAVAILABLE } else { codes::SYNTHESIZER_FAILED });
            }
            let gpu = (api.is_gpu_mode)(synthesizer);
            let mut core = Core { api, open_jtalk, synthesizer, gpu, version, voices: Vec::new() };
            if device == Device::Gpu && !gpu {
                return Err(codes::GPU_UNAVAILABLE);
            }
            if let Some(model) = model {
                core.voices = core.load(model)?;
            }
            Ok(core)
        }
    }

    /// Opens and loads one voice model; its characters and talk styles.
    fn load(&self, model: &Path) -> Result<Vec<Voice>, &'static str> {
        let path = c_path(model).ok_or(codes::MODEL_FAILED)?;
        let api = &self.api;
        // SAFETY: as in `start`; the model file is deleted once it is loaded or failed.
        unsafe {
            let mut file = ptr::null_mut();
            if (api.model_open)(path.as_ptr(), &mut file) != OK {
                return Err(codes::MODEL_FAILED);
            }
            let metas = take_string(api, (api.model_metas)(file));
            let loaded = (api.load_model)(self.synthesizer, file, (api.default_load_options)());
            (api.model_delete)(file);
            let voices = voices_of(&metas.unwrap_or_default());
            if loaded != OK || voices.is_empty() {
                return Err(codes::MODEL_FAILED);
            }
            Ok(voices)
        }
    }
}

/// A sentence's audio features, deleted when dropped.
struct Features {
    pointer: *mut c_void,
    delete: unsafe extern "C" fn(*mut c_void),
}

impl Drop for Features {
    fn drop(&mut self) {
        // SAFETY: made by `voicevox_synthesizer_create_audio_feature`, deleted once.
        unsafe { (self.delete)(self.pointer) }
    }
}

impl Synthesizer for Core {
    type Features = Features;

    fn audio_query(&self, text: &str, style: u32) -> Result<String, &'static str> {
        let text = CString::new(text).map_err(|_| codes::TEXT_INVALID)?;
        let api = &self.api;
        // SAFETY: as in `Core::start`.
        unsafe {
            let mut query = ptr::null_mut();
            let code = (api.audio_query)(self.synthesizer, text.as_ptr(), style, &mut query);
            if code != OK {
                return Err(request_code(code));
            }
            take_string(api, query).ok_or(codes::SYNTHESIS_FAILED)
        }
    }

    fn features(&self, query: &str, style: u32) -> Result<Features, &'static str> {
        let query = CString::new(query).map_err(|_| codes::SYNTHESIS_FAILED)?;
        let api = &self.api;
        // SAFETY: as in `Core::start`.
        unsafe {
            let mut pointer = ptr::null_mut();
            let code = (api.create_feature)(self.synthesizer, query.as_ptr(), style, (api.default_synthesis_options)(), &mut pointer);
            if code != OK || pointer.is_null() {
                return Err(request_code(code));
            }
            Ok(Features { pointer, delete: api.feature_delete })
        }
    }

    fn frames(&self, features: &Features) -> usize {
        // SAFETY: a live feature of this API.
        unsafe { (self.api.feature_len)(features.pointer) }
    }

    fn render(&self, features: &Features, start: usize, end: usize) -> Result<Vec<u8>, &'static str> {
        let api = &self.api;
        // SAFETY: as in `Core::start`; the slice borrows the live feature for the call.
        unsafe {
            let mut slice = FeatureSlice { audio_feature: ptr::null(), start_offset: 0, end: 0, end_is_inclusive: false, clamp: false, allow_start_exceeds_end: false };
            if (api.feature_slice)(features.pointer, start, end, false, false, false, &mut slice) != OK {
                return Err(codes::SYNTHESIS_FAILED);
            }
            let (mut length, mut pcm) = (0, ptr::null_mut());
            let code = (api.render)(self.synthesizer, slice, &mut length, &mut pcm);
            if code != OK {
                return Err(request_code(code));
            }
            Ok(take_bytes(api, pcm, length))
        }
    }

    fn whole(&self, query: &str, style: u32) -> Result<Vec<u8>, &'static str> {
        let query = CString::new(query).map_err(|_| codes::SYNTHESIS_FAILED)?;
        let api = &self.api;
        // SAFETY: as in `Core::start`.
        unsafe {
            let (mut length, mut wav) = (0, ptr::null_mut());
            let code = (api.synthesis)(self.synthesizer, query.as_ptr(), style, (api.default_synthesis_options)(), &mut length, &mut wav);
            if code != OK {
                return Err(request_code(code));
            }
            Ok(take_bytes(api, wav, length))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Serve,
    Measure,
    Check,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Arguments {
    mode: Mode,
    runtime: PathBuf,
    model: Option<PathBuf>,
    device: Device,
    threads: u16,
    synthesis: Synthesis,
    style: Option<u32>,
}

// Keep non-UTF-8 paths and leading hyphens, but never swallow a worker option as a path.
fn path_argument(value: OsString) -> Option<PathBuf> {
    match value.to_str() {
        Some("--measure" | "--check" | "--runtime" | "--model" | "--device" | "--threads" | "--synthesis" | "--style") => None,
        _ => Some(value.into()),
    }
}

/// The arguments, or `None` when they are not valid. A worker that reads aloud or measures
/// needs a model; a check takes none.
fn arguments(raw: impl IntoIterator<Item = OsString>) -> Option<Arguments> {
    let mut raw = raw.into_iter();
    let (mut mode, mut runtime, mut model, mut device, mut threads, mut synthesis, mut style) = (Mode::Serve, None, None, None, None, None, None);
    while let Some(flag) = raw.next() {
        let flag = flag.into_string().ok()?;
        let mut value = || raw.next();
        let text = |value: Option<OsString>| value.and_then(|value| value.into_string().ok());
        match flag.as_str() {
            "--measure" if mode == Mode::Serve => mode = Mode::Measure,
            "--check" if mode == Mode::Serve => mode = Mode::Check,
            "--runtime" => runtime = Some(path_argument(value()?)?),
            "--model" => model = Some(path_argument(value()?)?),
            "--device" => device = Some(Device::parse(&text(value())?)?),
            "--threads" => threads = Some(text(value())?.parse::<u16>().ok().filter(|n| (1..=MAX_THREADS).contains(n))?),
            "--synthesis" => synthesis = Some(Synthesis::parse(&text(value())?)?),
            "--style" => style = Some(text(value())?.parse::<u32>().ok()?),
            _ => return None,
        }
    }
    let device = device?;
    let needs_model = mode != Mode::Check;
    if needs_model != model.is_some() || (mode != Mode::Serve && synthesis.is_some()) || (mode != Mode::Measure && style.is_some()) {
        return None;
    }
    Some(Arguments { mode, runtime: runtime?, model, device, threads: threads.unwrap_or(device.threads()), synthesis: synthesis.unwrap_or(Synthesis::Parts), style })
}

fn write(event: Event) -> io::Result<()> {
    let stdout = io::stdout();
    let mut out = stdout.lock();
    event.write(&mut out)
}

fn failed(code: &'static str) -> ExitCode {
    let _ = write(Event::Failed { code });
    ExitCode::from(1)
}

fn run_check(args: &Arguments) -> ExitCode {
    match Core::start(&args.runtime, args.device, args.threads, None) {
        Ok(core) => {
            let _ = write(Event::Checked { version: core.version.clone(), gpu: core.gpu });
            ExitCode::SUCCESS
        }
        // The GPU route cannot start: whether the CPU can, so that the setup is still usable.
        Err(codes::GPU_UNAVAILABLE) => match Core::start(&args.runtime, Device::Cpu, Device::Cpu.threads(), None) {
            Ok(core) => {
                let _ = write(Event::Checked { version: core.version.clone(), gpu: false });
                ExitCode::from(3)
            }
            Err(code) => failed(code),
        },
        Err(code) => failed(code),
    }
}

fn run_measure(args: &Arguments) -> ExitCode {
    let core = match Core::start(&args.runtime, args.device, args.threads, args.model.as_deref()) {
        Ok(core) => core,
        Err(code) => return failed(code),
    };
    let Some(style) = args.style.or_else(|| core.voices.first().and_then(|voice| voice.styles.first()).map(|style| style.id)) else { return failed(codes::MODEL_FAILED) };
    let origin = Instant::now();
    match measure(&core, style, &|| origin.elapsed()) {
        Ok((audio_ms, elapsed_ms, first_part_ms)) => {
            let _ = write(Event::Measured(Measured { audio_ms, elapsed_ms, first_part_ms, gpu: core.gpu }));
            ExitCode::SUCCESS
        }
        Err(code) => failed(code),
    }
}

fn run_serve(args: &Arguments) -> ExitCode {
    let core = match Core::start(&args.runtime, args.device, args.threads, args.model.as_deref()) {
        Ok(core) => core,
        Err(code) => return failed(code),
    };
    let ready = Ready { version: core.version.clone(), gpu: core.gpu, threads: args.threads, synthesis: args.synthesis, voices: core.voices.clone() };
    if write(Event::Ready(ready)).is_err() {
        return ExitCode::from(1);
    }
    let (sender, requests) = channel();
    // The requests are read on a thread of their own, so a cancel arrives while a part renders.
    // A broken or closed input ends the worker: the app went away or broke the contract.
    let reader = thread::Builder::new().name("voicevox-requests".into()).spawn(move || {
        let mut input = io::stdin().lock();
        while let Ok(request) = Request::read(&mut input) {
            let quit = request == Request::Quit;
            if sender.send(request).is_err() || quit {
                return;
            }
        }
    });
    if reader.is_err() {
        return ExitCode::from(1);
    }
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let served = serve(&core, args.synthesis, &requests, &mut out);
    let _ = out.flush();
    if served.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn main() -> ExitCode {
    let Some(args) = arguments(std::env::args_os().skip(1)) else {
        let _ = write(Event::Failed { code: codes::ARGUMENTS_INVALID });
        return ExitCode::from(2);
    };
    match args.mode {
        Mode::Serve => run_serve(&args),
        Mode::Measure => run_measure(&args),
        Mode::Check => run_check(&args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Option<Arguments> {
        arguments(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn a_missing_path_cannot_consume_an_option() {
        for flag in ["--measure", "--check", "--runtime", "--model", "--device", "--threads", "--synthesis", "--style"] {
            assert_eq!(parse(&format!("--runtime {flag} --model m --device cpu")), None);
            assert_eq!(parse(&format!("--runtime r --model {flag} --device cpu")), None);
        }
        assert!(parse("--runtime -r --model ./--check --device cpu").is_some());
    }

    #[test]
    fn an_overflowing_unused_number_invalidates_all_model_metadata() {
        let speaker = r#"{"name":"A","speaker_uuid":"388f246b-8c41-4ac1-8e2d-5d79f3ff56d9","styles":[{"name":"S","id":2}]}"#;
        for field in [r#""name":"A""#, r#""name":"S""#] {
            let other = speaker.replace(field, &format!(r#"{field},"unused":1e999"#));
            let metas = format!("[{speaker},{other}]");
            assert_eq!(voices_of(&metas.replace("1e999", "1e308")).len(), 2);
            assert!(voices_of(&metas).is_empty());
        }
    }

    #[test]
    fn the_arguments_name_one_mode_and_what_it_needs() {
        let serve = parse("--runtime /r --model /m.vvm --device gpu").unwrap();
        assert_eq!((serve.mode, serve.threads, serve.synthesis), (Mode::Serve, 4, Synthesis::Parts), "the GPU route's threads");
        assert_eq!(parse("--runtime /r --model /m.vvm --device cpu --synthesis whole").unwrap().threads, 8);
        assert_eq!(parse("--measure --runtime /r --model /m.vvm --device cpu --style 3").unwrap().style, Some(3));
        assert_eq!(parse("--check --runtime /r --device gpu --threads 2").unwrap().threads, 2);
        for invalid in [
            "--runtime /r --model /m.vvm",                      // no device
            "--runtime /r --device cpu",                        // reading aloud needs a model
            "--check --runtime /r --model /m.vvm --device cpu", // a check takes none
            "--measure --runtime /r --model /m.vvm --device cpu --synthesis whole",
            "--runtime /r --model /m.vvm --device cpu --style 3",
            "--runtime /r --model /m.vvm --device cpu --threads 0", // never the automatic choice
            "--runtime /r --model /m.vvm --device cpu --threads 65",
            "--runtime /r --model /m.vvm --device cuda",
            "--measure --check --runtime /r --device cpu",
            "--runtime /r --model /m.vvm --device cpu --verbose",
        ] {
            assert_eq!(parse(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn a_models_talk_styles_are_its_voices() {
        let metas = r#"[
            {"name": "ずんだもん", "speaker_uuid": "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9", "styles": [
                {"name": "ノーマル", "id": 3, "type": "talk"}, {"name": "あまあま", "id": 1}, {"name": "ハミング", "id": 3060, "type": "frame_decode"}]},
            {"name": "歌", "speaker_uuid": "00000000-0000-0000-0000-000000000000", "styles": [{"name": "ソング", "id": 6000, "type": "singing_teacher"}]},
            {"name": "bad\u0007", "speaker_uuid": "x", "styles": [{"name": "a", "id": 1}]}
        ]"#;
        let voices = voices_of(metas);
        assert_eq!(voices.len(), 1, "a character with no talk style, or a bad name, is left out");
        assert_eq!(voices[0].styles, vec![Style { id: 3, name: "ノーマル".into() }, Style { id: 1, name: "あまあま".into() }]);
        assert!(voices_of("not json").is_empty());
    }

    #[test]
    fn synthesis_failures_have_fixed_codes() {
        assert_eq!(request_code(STYLE_NOT_FOUND), codes::STYLE_MISSING);
        assert_eq!(request_code(ANALYZE_TEXT), codes::TEXT_INVALID);
        assert_eq!(request_code(8), codes::SYNTHESIS_FAILED);
    }

    #[test]
    fn arguments_check_thread_bounds_device_case_and_mode_combinations() {
        assert_eq!(parse("--runtime /r --model /m.vvm --device cpu --threads 1").unwrap().threads, 1);
        assert_eq!(parse("--runtime /r --model /m.vvm --device cpu --threads 64").unwrap().threads, 64);
        assert_eq!(parse("--runtime /r --model /m.vvm --device cpu --synthesis whole").unwrap().synthesis, Synthesis::Whole);
        for invalid in [
            "--runtime /r --model /m.vvm --device GPU",
            "--runtime /r --model /m.vvm --device CPU",
            "--runtime /r --model /m.vvm --device cpu --threads 65536",
            "--check --check --runtime /r --device cpu",
            "--check --runtime /r --device cpu --style 3",
            "--model /m.vvm --device cpu",
        ] {
            assert_eq!(parse(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn arguments_keep_the_last_value_and_exact_paths() {
        for path in ["", "a b", "辞書/声", "./--check", "./a//b", "../m", "C:\\voice", "é", "e\u{0301}", " "] {
            for device in ["cpu", "gpu"] {
                let opposite = if device == "gpu" { "cpu" } else { "gpu" };
                let expected_device = Device::parse(device).unwrap();
                let serve =
                    arguments(["--runtime", "old", "--model", "old", "--device", opposite, "--runtime", path, "--model", path, "--device", device, "--threads", "3"].map(OsString::from)).unwrap();
                assert_eq!(serve.mode, Mode::Serve);
                assert_eq!(serve.device, expected_device);
                assert_eq!(serve.runtime.as_os_str(), path);
                assert_eq!(serve.model.as_deref().map(Path::as_os_str), Some(std::ffi::OsStr::new(path)));

                let check = arguments(["--check", "--runtime", "old", "--device", opposite, "--runtime", path, "--device", device].map(OsString::from)).unwrap();
                assert_eq!(check.mode, Mode::Check);
                assert_eq!(check.device, expected_device);
                assert_eq!(check.runtime.as_os_str(), path);
                assert_eq!(check.model, None);
            }
        }
    }

    #[test]
    fn request_code_maps_aliases_and_falls_back_on_other_codes() {
        assert_eq!(request_code(MODEL_NOT_FOUND), codes::STYLE_MISSING);
        assert_eq!(request_code(INVALID_UTF8), codes::TEXT_INVALID);
        for code in [0, 5, 8, 10, 13, -1, i32::MIN, i32::MAX] {
            assert_eq!(request_code(code), codes::SYNTHESIS_FAILED, "code {code}");
        }
    }

    #[test]
    fn voices_of_filters_styles_and_checks_each_speaker_field_separately() {
        let valid_uuid = "388f246b-8c41-4ac1-8e2d-5d79f3ff56d9";
        let metas = format!(
            r#"[
                {{"name": "話者A", "speaker_uuid": "{valid_uuid}", "styles": [
                    {{"name": "ストリーミング", "id": 0, "type": "streaming_talk"}},
                    {{"name": "上限", "id": 4294967295, "type": "talk"}},
                    {{"name": "超過", "id": 4294967296, "type": "talk"}},
                    {{"name": "", "id": 1, "type": "talk"}},
                    {{"name": "制御\u0007", "id": 2, "type": "talk"}}
                ]}},
                {{"name": "bad\u0007", "speaker_uuid": "{valid_uuid}", "styles": [{{"name": "ok", "id": 1}}]}},
                {{"name": "正常名", "speaker_uuid": "388f246b-8c41-4ac1-8e2d-5d79f3ff56dx", "styles": [{{"name": "ok", "id": 1}}]}}
            ]"#
        );
        let voices = voices_of(&metas);
        assert_eq!(voices.len(), 1);
        assert_eq!(voices[0].name, "話者A");
        assert_eq!(voices[0].styles, vec![Style { id: 0, name: "ストリーミング".into() }, Style { id: u32::MAX, name: "上限".into() }]);
    }
}
