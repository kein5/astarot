//! The ONNX Runtime library and environment of an ASTAROT process, shared by chat reading
//! (`native/ocr-runtime`), local translation (`native/translate-onnx`), local TTS (`native/tts`) and the RVC worker
//! (`native/rvc-runtime`).
//!
//! `ort` keeps the first library a process loads and allows one environment per process. When
//! chat reading and translation each built their own, the second one was left without ONNX
//! Runtime for the whole run (issue #509). Every crate therefore takes the library and the
//! environment from here, and only this crate makes an environment.
//!
//! With `load-dynamic` (the default, and the form the app and the RVC worker use) the library is
//! found in this order:
//!
//! 1. `ORT_DYLIB_PATH`, when set and not empty;
//! 2. the library the app ships ([`use_library`], `_internal/onnxruntime`);
//! 3. `onnxruntime.dll` (`libonnxruntime.so`) by name, which `ort` looks for beside the
//!    executable first and then as the system does.
//!
//! [`load`] instead loads exactly the given file, as the RVC worker does with the runtime it was
//! given. Which execution providers exist depends on the library that is loaded (the CPU build,
//! the CUDA build, the DirectML build, ...).
//!
//! A GPU build needs other libraries loaded before it from its own folder, because the system's
//! loader does not look for them beside it. [`Build`] is the one table of them, for the app
//! ([`use_build`]) and for the RVC worker, which loads them in a process of its own
//! ([`preload_build`], #1347).
//!
//! Nothing here logs. An error carries ONNX Runtime's message, never model input or output.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ort::environment::Environment;

/// The name the environment is made with (it appears in ONNX Runtime's own log lines only).
pub const ENVIRONMENT_NAME: &str = "astarot";
/// The variable that names the library to load; it wins over everything else.
pub const LIBRARY_VARIABLE: &str = "ORT_DYLIB_PATH";
/// The variable that stops ONNX Runtime's usage reports before its environment exists.
pub const DISABLE_TELEMETRY_VARIABLE: &str = "ORT_DISABLE_TELEMETRY";

/// Why ONNX Runtime cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The library could not be loaded or the environment could not be made. ONNX Runtime's
    /// message, kept for logs; it names no model input or output.
    Unavailable(String),
    /// [`load`] was called after the library had been chosen (by [`load`], [`ensure_library`] or
    /// [`environment`]): the process keeps the library it loaded first.
    AlreadyLoaded,
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unavailable(message) => write!(formatter, "ONNX Runtime is unavailable: {message}"),
            Error::AlreadyLoaded => formatter.write_str("ONNX Runtime was already loaded"),
        }
    }
}

impl std::error::Error for Error {}

/// Stops ONNX Runtime's usage reports for this process and the processes it starts (issue #518).
///
/// The official Linux build (1.31) sets up its uploader when the library makes its first
/// environment: it writes a `deviceid` and an event store under `~/.cache/Microsoft/DeveloperTools`
/// and sends a `ProcessInfo` event to Microsoft. Only `ORT_DISABLE_TELEMETRY` stops that; the
/// environment option (`with_telemetry(false)`, which the environment here also sets) comes too
/// late for the first event and the files. The Windows build writes ETW events instead and
/// honours only the option. These reports are not the app's opt-in telemetry and never depend on
/// its consent setting.
///
/// # Safety
///
/// Changes the process environment: call at the start of `main`, before other threads run.
pub unsafe fn disable_telemetry_for_process() {
    unsafe { std::env::set_var(DISABLE_TELEMETRY_VARIABLE, "1") };
}

/// The file name of the library on this platform.
pub fn library_name() -> String {
    format!("{}onnxruntime{}", std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX)
}

/// The CUDA provider's library, beside ONNX Runtime's in a CUDA build; a CPU build has none.
pub const CUDA_PROVIDER: &str = if cfg!(windows) { "onnxruntime_providers_cuda.dll" } else { "libonnxruntime_providers_cuda.so" };

/// DirectML itself, beside ONNX Runtime's library in the DirectML build.
pub const DIRECTML_LIBRARY: &str = "DirectML.dll";

/// NVIDIA's CUDA 13 and cuDNN 9 libraries that the CUDA provider of ONNX Runtime 1.31 needs, in an
/// order that loads each after those it links to.
#[cfg(windows)]
const CUDA_LIBRARIES: &[&str] = &[
    "cudart64_13.dll",
    "cublasLt64_13.dll",
    "cublas64_13.dll",
    "curand64_10.dll",
    "nvrtc-builtins64_134.dll",
    "nvrtc64_130_0.dll",
    "cudnn64_9.dll",
    "cudnn_graph64_9.dll",
    "cudnn_ops64_9.dll",
    "cudnn_heuristic64_9.dll",
    "cudnn_cnn64_9.dll",
    "cudnn_adv64_9.dll",
    "cudnn_ext64_9.dll",
    "cudnn_engines_precompiled64_9.dll",
    "cudnn_engines_runtime_compiled64_9.dll",
    "cudnn_engines_tensor_ir64_9.dll",
];
#[cfg(not(windows))]
const CUDA_LIBRARIES: &[&str] = &[
    "libcudart.so.13",
    "libcublasLt.so.13",
    "libcublas.so.13",
    "libcurand.so.10",
    "libnvrtc-builtins.so.13.4",
    "libnvrtc.so.13",
    "libcudnn.so.9",
    "libcudnn_graph.so.9",
    "libcudnn_ops.so.9",
    "libcudnn_heuristic.so.9",
    "libcudnn_cnn.so.9",
    "libcudnn_adv.so.9",
    "libcudnn_ext.so.9",
    "libcudnn_engines_precompiled.so.9",
    "libcudnn_engines_runtime_compiled.so.9",
    "libcudnn_engines_tensor_ir.so.9",
];

/// A build of ONNX Runtime in a folder of its own, by what it needs loaded before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Build {
    /// The CPU build, the one the packages ship: nothing.
    Cpu,
    /// The CUDA build: NVIDIA's CUDA and cuDNN libraries.
    Cuda,
    /// The DirectML build (Windows): `DirectML.dll`.
    DirectMl,
}

impl Build {
    /// The libraries in the build's folder to load before ONNX Runtime, by file name.
    pub fn dependencies(self) -> &'static [&'static str] {
        match self {
            Build::Cpu => &[],
            Build::Cuda => CUDA_LIBRARIES,
            Build::DirectMl => &[DIRECTML_LIBRARY],
        }
    }

    /// ONNX Runtime's library in `folder`.
    pub fn library_in(self, folder: &Path) -> PathBuf {
        folder.join(library_name())
    }

    /// [`Build::dependencies`] in `folder`.
    pub fn dependencies_in(self, folder: &Path) -> Vec<PathBuf> {
        self.dependencies().iter().map(|name| folder.join(name)).collect()
    }
}

static SHIPPED_LIBRARY: OnceLock<PathBuf> = OnceLock::new();
static DEPENDENCIES: OnceLock<Vec<PathBuf>> = OnceLock::new();

/// The library the app ships (`_internal/onnxruntime`), used when `ORT_DYLIB_PATH` is not set.
/// Call once, before ONNX Runtime is first used; a later call changes nothing.
pub fn use_library(path: PathBuf) {
    use_library_with(path, Vec::new());
}

/// As [`use_library`], for a library that needs others loaded before it: the CUDA build of ONNX
/// Runtime needs NVIDIA's libraries, the DirectML build needs `DirectML.dll`, and the system's
/// loader does not look for them beside the library. They are loaded first when this library is
/// the one loaded (not when `ORT_DYLIB_PATH` names another). One that cannot be loaded leaves
/// ONNX Runtime itself usable on the CPU; the provider that needed it then fails to start.
pub fn use_library_with(path: PathBuf, dependencies: Vec<PathBuf>) {
    if SHIPPED_LIBRARY.set(path).is_ok() {
        let _ = DEPENDENCIES.set(dependencies);
    }
}

/// [`use_library_with`] for the build in `folder`: its library, and the libraries it needs first.
pub fn use_build(folder: &Path, build: Build) {
    use_library_with(build.library_in(folder), build.dependencies_in(folder));
}

/// The libraries to load before ONNX Runtime: those of [`use_library_with`], unless the variable
/// names the library.
#[cfg_attr(not(feature = "load-dynamic"), allow(dead_code))]
fn dependencies_to_load(variable: Option<OsString>) -> Vec<PathBuf> {
    if variable.is_some_and(|path| !path.is_empty()) {
        Vec::new()
    } else {
        DEPENDENCIES.get().cloned().unwrap_or_default()
    }
}

/// Loads each library that can be loaded, again until nothing more can (one may need another
/// listed after it). Returns those that could not be loaded.
#[cfg(feature = "load-dynamic")]
fn preload(mut pending: Vec<PathBuf>) -> Vec<PathBuf> {
    while !pending.is_empty() {
        let before = pending.len();
        pending.retain(|path| ort::util::preload_dylib(path).is_err());
        if pending.len() == before {
            break;
        }
    }
    pending
}

/// Loads the libraries the build in `folder` needs ([`Build::dependencies`]), for a process that
/// then loads exactly that build ([`load`]): the RVC worker. Returns those that could not be
/// loaded; the provider that needs one then fails to start.
#[cfg(feature = "load-dynamic")]
pub fn preload_build(folder: &Path, build: Build) -> Vec<PathBuf> {
    preload(build.dependencies_in(folder))
}

static NOT_PRELOADED: OnceLock<usize> = OnceLock::new();

/// How many of the libraries of [`use_library_with`] could not be loaded before ONNX Runtime
/// (`None` before ONNX Runtime was loaded), for the log.
pub fn dependencies_missing() -> Option<usize> {
    NOT_PRELOADED.get().copied()
}

/// The library [`environment`] loads: `ORT_DYLIB_PATH`, else the shipped one ([`use_library`]),
/// else the bare name.
pub fn library_path() -> PathBuf {
    resolve(std::env::var_os(LIBRARY_VARIABLE), SHIPPED_LIBRARY.get().cloned())
}

/// [`library_path`] from its inputs.
fn resolve(variable: Option<OsString>, shipped: Option<PathBuf>) -> PathBuf {
    variable.filter(|path| !path.is_empty()).map(PathBuf::from).or(shipped).unwrap_or_else(|| library_name().into())
}

/// Whether a library is where [`library_path`] points without searching the system: the given
/// file, or the file beside the executable. Cheap; loads nothing.
pub fn library_present() -> bool {
    let executable_dir = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    present(&library_path(), executable_dir.as_deref())
}

/// [`library_present`] from its inputs.
fn present(path: &Path, executable_dir: Option<&Path>) -> bool {
    if path.is_absolute() {
        return path.is_file();
    }
    executable_dir.is_some_and(|dir| dir.join(path).is_file())
}

static ENVIRONMENT: OnceLock<std::result::Result<Environment, String>> = OnceLock::new();

// Provider discovery needs the library's API, but no environment or session.
// Both explicit and default loads reserve the same process-wide choice, even on failure.
#[cfg(feature = "load-dynamic")]
static LIBRARY: OnceLock<Result<(), String>> = OnceLock::new();

/// Makes the provider API available without creating an environment.
pub fn ensure_library() -> Result<(), Error> {
    #[cfg(feature = "load-dynamic")]
    LIBRARY
        .get_or_init(|| {
            let missing = preload(dependencies_to_load(std::env::var_os(LIBRARY_VARIABLE)));
            let _ = NOT_PRELOADED.set(missing.len());
            ort::init_from(library_path()).map(|_| ()).map_err(|error| error.to_string())
        })
        .clone()
        .map_err(Error::Unavailable)?;
    Ok(())
}

/// The process's one ONNX Runtime environment, made on first use from the chosen library.
pub fn environment() -> Result<&'static Environment, Error> {
    ensure_library()?;
    ENVIRONMENT
        .get_or_init(|| ort::init().with_name(ENVIRONMENT_NAME).with_telemetry(false).build().map_err(|error| error.to_string()))
        .as_ref()
        .map_err(|message| Error::Unavailable(message.clone()))
}

/// Whether ONNX Runtime can be used in this process, loading it if needed. With a linked build
/// this is always true; a dynamically loaded library may be missing.
pub fn is_available() -> bool {
    environment().is_ok()
}

/// Loads exactly `library` (ignoring `ORT_DYLIB_PATH` and [`use_library`]) and makes the
/// environment from it. Call before anything uses ONNX Runtime: once the library has been chosen, this
/// returns [`Error::AlreadyLoaded`] and changes nothing.
#[cfg(feature = "load-dynamic")]
pub fn load(library: &Path) -> Result<(), Error> {
    let mut fresh = false;
    LIBRARY.get_or_init(|| {
        fresh = true;
        ort::init_from(library).map(|_| ()).map_err(|error| error.to_string())
    });
    if !fresh {
        return Err(Error::AlreadyLoaded);
    }
    environment().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variable_wins_then_the_shipped_library_then_the_name() {
        let shipped = PathBuf::from("/app/_internal/onnxruntime").join(library_name());
        assert_eq!(resolve(Some("/opt/ort/custom".into()), Some(shipped.clone())), PathBuf::from("/opt/ort/custom"));
        assert_eq!(resolve(Some("".into()), Some(shipped.clone())), shipped);
        assert_eq!(resolve(None, Some(shipped.clone())), shipped);
        assert_eq!(resolve(None, None), PathBuf::from(library_name()));
        assert_eq!(resolve(Some("".into()), None), PathBuf::from(library_name()));
    }

    #[test]
    fn the_variable_also_leaves_out_the_chosen_librarys_dependencies() {
        // Nothing chosen in this test process: no dependencies either way.
        assert!(dependencies_to_load(None).is_empty());
        assert!(dependencies_to_load(Some("/opt/ort/custom".into())).is_empty());
    }

    #[test]
    fn the_library_name_is_the_platform_one() {
        let name = library_name();
        if cfg!(windows) {
            assert_eq!(name, "onnxruntime.dll");
        } else if cfg!(target_os = "macos") {
            assert_eq!(name, "libonnxruntime.dylib");
        } else {
            assert_eq!(name, "libonnxruntime.so");
        }
    }

    #[test]
    fn presence_looks_at_the_file_or_beside_the_executable_only() {
        let dir = std::env::temp_dir().join(format!("astarot-onnx-runtime-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(library_name());
        assert!(!present(&file, None));
        assert!(!present(Path::new(&library_name()), Some(&dir)));
        std::fs::write(&file, b"").unwrap();
        assert!(present(&file, None));
        assert!(present(Path::new(&library_name()), Some(&dir)));
        // A bare name is never searched for on the system.
        assert!(!present(Path::new(&library_name()), None));
        // A folder is not a library.
        assert!(!present(&dir, None));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn each_build_names_the_libraries_it_needs_first_in_its_own_folder() {
        let folder = Path::new("/runtimes/onnxruntime-cuda/lib");
        assert!(Build::Cpu.dependencies().is_empty());
        assert_eq!(Build::DirectMl.dependencies(), ["DirectML.dll"]);
        let cuda = Build::Cuda.dependencies();
        assert_eq!(cuda.len(), 16);
        // The CUDA runtime first; every name once; none of ONNX Runtime's own.
        assert!(cuda[0].contains("cudart"), "{cuda:?}");
        assert_eq!(cuda.iter().collect::<std::collections::BTreeSet<_>>().len(), cuda.len());
        assert!(cuda.iter().all(|name| !name.contains("onnxruntime") && name.contains(if cfg!(windows) { ".dll" } else { ".so." })), "{cuda:?}");
        for build in [Build::Cpu, Build::Cuda, Build::DirectMl] {
            assert_eq!(build.library_in(folder), folder.join(library_name()));
            assert_eq!(build.dependencies_in(folder), build.dependencies().iter().map(|name| folder.join(name)).collect::<Vec<_>>());
        }
        assert!(CUDA_PROVIDER.contains("onnxruntime_providers_cuda") && CUDA_PROVIDER.ends_with(if cfg!(windows) { ".dll" } else { ".so" }));
    }

    #[cfg(feature = "load-dynamic")]
    #[test]
    fn a_build_whose_libraries_are_not_there_loads_none_of_them() {
        let folder = std::env::temp_dir().join(format!("astarot-onnx-runtime-build-{}", std::process::id()));
        assert_eq!(preload_build(&folder, Build::Cuda), Build::Cuda.dependencies_in(&folder), "every one is reported");
        assert_eq!(preload_build(&folder, Build::DirectMl), [folder.join(DIRECTML_LIBRARY)]);
        assert!(preload_build(&folder, Build::Cpu).is_empty(), "the CPU build needs nothing");
    }

    #[test]
    #[ignore = "requires ORT_DYLIB_PATH and ORT_DISABLE_TELEMETRY=1"]
    fn provider_discovery_does_not_create_an_environment() {
        use ort::ep::ExecutionProvider;
        assert_eq!(std::env::var(DISABLE_TELEMETRY_VARIABLE).as_deref(), Ok("1"));
        ensure_library().unwrap();
        assert!(ort::ep::CPU::is_available().unwrap());
        assert!(ENVIRONMENT.get().is_none());
        assert!(environment().is_ok());
    }

    #[test]
    fn errors_say_what_happened() {
        assert_eq!(Error::AlreadyLoaded.to_string(), "ONNX Runtime was already loaded");
        assert_eq!(Error::Unavailable("not found".into()).to_string(), "ONNX Runtime is unavailable: not found");
    }
}
