//! The one OpenVR connection of the process.
//!
//! `VR_InitInternal2` and `VR_ShutdownInternal` act on the whole process: the client library
//! keeps one connection, and shutting it down invalidates every function table anyone fetched.
//! The VR overlay (`astarot-vr-overlay`) and the OCR capture (`ocr-runtime`) both connect, so each
//! takes a [`Lease`] here instead of calling them itself. The first lease initializes OpenVR as a
//! background application, the last one dropped shuts it down, and a part that lets go never
//! breaks the other's tables.
//!
//! When SteamVR asks applications to quit, the part that read the event calls
//! [`Lease::end_connection`]. The other part sees [`Lease::closing`] and lets go, and nobody can
//! take a new lease on the old connection until every holder has: the next lease then connects
//! anew.
//!
//! The library (`openvr_api`, BSD-3-Clause, Valve) is looked for here only ([`candidates`]): the
//! variable that names it, the file beside the executable, the one the app ships ([`use_library`])
//! and the system's search. It is loaded the first time a part asks for it ([`load_library`],
//! [`is_library_present`] or a lease) and kept loaded, so a part that checks for it every few
//! seconds loads nothing again (#1347).
//!
//! The crates call the library's function tables by position. They declare each position with
//! the name of its function ([`fn_table!`]), and their tests check every one against pyopenvr's
//! tables (`REFERENCE_FN_TABLES`, enabled with the `test-support` feature).

use std::ffi::{CStr, CString, c_char, c_void};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// `VRApplication_Background`: never steals focus from the scene application.
const APPLICATION_BACKGROUND: i32 = 3;

/// The processes whose running tells that SteamVR runs (#944). The VR overlay and the OCR
/// capture connect only while one of them runs, so they never start SteamVR and never keep
/// trying one that is not there.
/// - `vrserver` is SteamVR's server: it runs while SteamVR does, and only then.
/// - `vrmonitor` is SteamVR's status window, the only process Python looked for
///   (`process_check.py`). SteamVR on a Steam Frame runs without it.
pub const STEAMVR_PROCESSES: [&str; 2] =
    if cfg!(windows) { ["vrserver.exe", "vrmonitor.exe"] } else { ["vrserver", "vrmonitor"] };

/// Why no lease was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// None of the candidates could be loaded.
    LibraryNotFound,
    /// The library lacks this entry point.
    MissingSymbol(&'static str),
    /// `VR_InitInternal2` failed with this `EVRInitError`.
    Init(i32),
    /// SteamVR asked to quit and another part still holds the old connection; try later.
    Closing,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::LibraryNotFound => f.write_str("openvr_api_not_found"),
            Error::MissingSymbol(name) => write!(f, "{name} missing"),
            Error::Init(error) => write!(f, "VRInitError {error}"),
            Error::Closing => f.write_str("openvr_connection_closing"),
        }
    }
}

impl std::error::Error for Error {}

/// The positions a crate calls in one OpenVR function table, declared with [`fn_table!`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FnTable {
    /// The interface version, such as `IVRSystem_023`. [`Lease::interface`] takes it after
    /// `FnTable:`.
    pub interface: &'static str,
    /// Each position called, with the name of the function there in pyopenvr's table
    /// (`IVRSystem_FnTable` and so on, the order of `openvr_capi.h`).
    pub functions: &'static [(usize, &'static str)],
}

impl FnTable {
    /// The positions whose function in `reference` (the table's function names, in order) is
    /// not the declared one, such as `IVRSystem_023[33] is getHiddenAreaMesh, not getControllerState`.
    pub fn mismatches<S: AsRef<str>>(&self, reference: &[S]) -> Vec<String> {
        let interface = self.interface;
        self.functions
            .iter()
            .filter_map(|&(index, name)| match reference.get(index).map(AsRef::as_ref) {
                Some(found) if found == name => None,
                Some(found) => Some(format!("{interface}[{index}] is {found}, not {name}")),
                None => Some(format!("{interface}[{index}] is past the end of the table ({} functions), not {name}", reference.len())),
            })
            .collect()
    }
}

/// pyopenvr 2.12.1401's function tables, as JSON: for each interface version the crates call,
/// the names of its functions in table order (`tables`). Written by
/// `reference/dump_reference.py`; for the tests of the crates that call the tables.
#[cfg(any(test, feature = "test-support"))]
pub const REFERENCE_FN_TABLES: &str = include_str!("../tests/data/pyopenvr_fn_tables.json");

/// Declares positions in an OpenVR function table, each with the name of the function there.
///
/// The client library's tables are arrays of function pointers in the order of `openvr_capi.h`,
/// and the crates call them by position. A wrong position calls another function with the same
/// arguments and no error: #610 called `GetHiddenAreaMesh` (33) for `GetControllerState` (34),
/// which took the controller's index for the address of its result and crashed the app. The
/// macro makes a constant for each position and a [`FnTable`] that lists them all with their
/// names, so that the tests can check every one against `REFERENCE_FN_TABLES`.
///
/// ```
/// astarot_openvr_client::fn_table! {
///     SYSTEM = "IVRSystem_023";
///     POLL_NEXT_EVENT = 29 => "pollNextEvent",
///     #[cfg(windows)]
///     DXGI_OUTPUT_INFO = 7 => "getDXGIOutputInfo",
/// }
/// assert_eq!(POLL_NEXT_EVENT, 29);
/// assert_eq!(SYSTEM.functions, [(29, "pollNextEvent"), (7, "getDXGIOutputInfo")]);
/// ```
///
/// Attributes apply to the constant only: a position under `#[cfg(...)]` stays in the
/// [`FnTable`], so a build for one system checks the other systems' positions too.
#[macro_export]
macro_rules! fn_table {
    ($vis:vis $table:ident = $interface:expr; $($(#[$attr:meta])* $name:ident = $index:literal => $function:literal),+ $(,)?) => {
        #[allow(dead_code)]
        $vis const $table: $crate::FnTable = $crate::FnTable { interface: $interface, functions: &[$(($index, $function)),+] };
        $($(#[$attr])* $vis const $name: usize = $index;)+
    };
}

/// A buffer the runtime writes a C string into: an application key, a property, a device's
/// render model name.
///
/// The functions are told the buffer's size, and nothing promises that what comes back ends
/// within it. Reading it with `CStr::from_ptr` would then run past the buffer, so the text is read
/// only up to the first NUL or the end, whichever comes first (#1354).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StringBuffer {
    bytes: Vec<u8>,
}

impl StringBuffer {
    /// A buffer of `size` bytes (at least one), all NUL.
    pub fn new(size: usize) -> Self {
        StringBuffer { bytes: vec![0; size.max(1)] }
    }

    /// Where the runtime writes; [`StringBuffer::size`] bytes.
    pub fn as_mut_ptr(&mut self) -> *mut c_char {
        self.bytes.as_mut_ptr().cast()
    }

    /// The size to tell the runtime (`unBufferSize`).
    pub fn size(&self) -> u32 {
        u32::try_from(self.bytes.len()).unwrap_or(u32::MAX)
    }

    /// Makes the buffer `size` bytes, all NUL, for a call again after the runtime said it needs
    /// that many.
    pub fn resize(&mut self, size: usize) {
        self.bytes = vec![0; size.max(1)];
    }

    /// The string, when the runtime ended it within the buffer; to hand back to the runtime.
    pub fn c_str(&self) -> Option<&CStr> {
        CStr::from_bytes_until_nul(&self.bytes).ok()
    }

    /// The text up to the first NUL, or the whole buffer when there is none; invalid UTF-8 is
    /// replaced.
    pub fn text(&self) -> String {
        let end = self.bytes.iter().position(|&byte| byte == 0).unwrap_or(self.bytes.len());
        String::from_utf8_lossy(&self.bytes[..end]).into_owned()
    }
}

/// The three entry points the connection needs; the real one is the client library.
trait Backend: Send + Sync {
    /// `VR_InitInternal2`; the `EVRInitError`, 0 on success.
    fn init(&self) -> i32;
    /// `VR_ShutdownInternal`.
    fn shutdown(&self);
    /// `VR_GetGenericInterface`.
    fn interface(&self, name: &str) -> Result<*const *const c_void, i32>;
}

struct State {
    backend: Option<Arc<dyn Backend>>,
    holders: usize,
    closing: bool,
}

struct Registry {
    state: Mutex<State>,
}

impl Registry {
    const fn new() -> Self {
        Registry { state: Mutex::new(State { backend: None, holders: 0, closing: false }) }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The library loaded, loading it with `load` when none is yet. It is kept for the process; a
    /// failure keeps nothing, so the next call looks again.
    fn library(state: &mut State, load: impl FnOnce() -> Result<Arc<dyn Backend>, Error>) -> Result<Arc<dyn Backend>, Error> {
        if let Some(backend) = &state.backend {
            return Ok(Arc::clone(backend));
        }
        let backend = load()?;
        state.backend = Some(Arc::clone(&backend));
        Ok(backend)
    }

    fn load(&self, load: impl FnOnce() -> Result<Arc<dyn Backend>, Error>) -> Result<(), Error> {
        Self::library(&mut self.lock(), load).map(|_| ())
    }

    fn acquire(&'static self, load: impl FnOnce() -> Result<Arc<dyn Backend>, Error>) -> Result<Lease, Error> {
        let mut state = self.lock();
        if state.holders > 0 {
            if state.closing {
                return Err(Error::Closing);
            }
            state.holders += 1;
            let backend = Arc::clone(state.backend.as_ref().expect("held connections have a library"));
            return Ok(Lease { registry: self, backend });
        }
        let backend = Self::library(&mut state, load)?;
        let error = backend.init();
        if error != 0 {
            return Err(Error::Init(error));
        }
        state.holders = 1;
        state.closing = false;
        Ok(Lease { registry: self, backend })
    }

    fn release(&self) {
        let mut state = self.lock();
        if state.holders == 0 {
            return;
        }
        state.holders -= 1;
        if state.holders == 0 {
            state.closing = false;
            if let Some(backend) = &state.backend {
                backend.shutdown();
            }
        }
    }
}

/// A hold on the process's OpenVR connection; dropping the last one shuts OpenVR down.
///
/// Function tables fetched through a lease stay valid while it is held. Drop whatever uses them
/// (overlays, mirror textures) before the lease.
pub struct Lease {
    registry: &'static Registry,
    backend: Arc<dyn Backend>,
}

impl Lease {
    /// The function table `name` (for example `FnTable:IVRSystem_023`), or the
    /// `EVRInitError` that `VR_GetGenericInterface` gave.
    pub fn interface(&self, name: &str) -> Result<*const *const c_void, i32> {
        self.backend.interface(name)
    }

    /// SteamVR asked applications to quit: every holder should let go, and no new lease is
    /// given on this connection.
    pub fn end_connection(&self) {
        // This lease holds the connection, so it is the current one.
        self.registry.lock().closing = true;
    }

    /// Whether some holder ended this connection; let go of the lease and take a new one later.
    pub fn closing(&self) -> bool {
        self.registry.lock().closing
    }
}

impl fmt::Debug for Lease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lease").finish_non_exhaustive()
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.registry.release();
    }
}

type InitFn = unsafe extern "C" fn(*mut i32, i32, *const c_char) -> u32;
type ShutdownFn = unsafe extern "C" fn();
type InterfaceFn = unsafe extern "C" fn(*const c_char, *mut i32) -> *mut c_void;

struct Library {
    _library: libloading::Library,
    init: InitFn,
    shutdown: ShutdownFn,
    get_interface: InterfaceFn,
}

impl Library {
    fn open(library: libloading::Library) -> Result<Library, Error> {
        unsafe {
            let init = *library.get::<InitFn>(b"VR_InitInternal2\0").map_err(|_| Error::MissingSymbol("VR_InitInternal2"))?;
            let shutdown =
                *library.get::<ShutdownFn>(b"VR_ShutdownInternal\0").map_err(|_| Error::MissingSymbol("VR_ShutdownInternal"))?;
            let get_interface = *library
                .get::<InterfaceFn>(b"VR_GetGenericInterface\0")
                .map_err(|_| Error::MissingSymbol("VR_GetGenericInterface"))?;
            Ok(Library { _library: library, init, shutdown, get_interface })
        }
    }
}

impl Backend for Library {
    fn init(&self) -> i32 {
        let mut error = 0i32;
        unsafe { (self.init)(&mut error, APPLICATION_BACKGROUND, std::ptr::null()) };
        error
    }

    fn shutdown(&self) {
        unsafe { (self.shutdown)() };
    }

    fn interface(&self, name: &str) -> Result<*const *const c_void, i32> {
        let Ok(name) = CString::new(name) else { return Err(-1) };
        let mut error = 0i32;
        let pointer = unsafe { (self.get_interface)(name.as_ptr(), &mut error) };
        if error != 0 || pointer.is_null() {
            return Err(error);
        }
        Ok(pointer as *const *const c_void)
    }
}

fn load(candidates: &[PathBuf]) -> Result<Arc<dyn Backend>, Error> {
    for candidate in candidates {
        // A bare name goes through the system's search; a path must exist.
        if candidate.components().count() > 1 && !candidate.is_file() {
            continue;
        }
        if let Ok(library) = unsafe { libloading::Library::new(candidate) } {
            return Ok(Arc::new(Library::open(library)?));
        }
    }
    Err(Error::LibraryNotFound)
}

static REGISTRY: Registry = Registry::new();

/// A lease on the process's OpenVR connection, connecting first when nobody holds one. The client
/// library is the one loaded already, else the first of [`candidates`] that loads.
pub fn acquire() -> Result<Lease, Error> {
    REGISTRY.acquire(|| load(&candidates()))
}

/// Loads the client library (the first of [`candidates`] that loads) without connecting, and keeps
/// it for the process: later calls and every lease use the one loaded, and nothing is unloaded. A
/// failure keeps nothing, so the next call looks again.
pub fn load_library() -> Result<(), Error> {
    REGISTRY.load(|| load(&candidates()))
}

/// Whether the client library can be loaded, for a part that checks before it connects (the OCR's
/// headset view, Talk AI's VR view). The first call that finds it loads it ([`load_library`]);
/// after that the answer loads nothing.
pub fn is_library_present() -> bool {
    load_library().is_ok()
}

static SHIPPED_LIBRARY: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// The client library the app ships (`_internal/openvr`), as the start found it. Set once, before
/// the library is first looked for; a later call changes nothing.
pub fn use_library(path: PathBuf) {
    let _ = SHIPPED_LIBRARY.set(path);
}

/// The library's file name beside the executable and in the system's search.
fn library_name() -> &'static str {
    if cfg!(windows) { "openvr_api.dll" } else { "libopenvr_api.so" }
}

/// Where the client library is looked for, in order (the first that loads is used):
///
/// 1. `ASTAROT_OPENVR_API` (or `VRCT_OPENVR_API`), when set;
/// 2. `openvr_api.dll` (`libopenvr_api.so`) beside the executable;
/// 3. the library the app ships ([`use_library`]);
/// 4. the same name through the system's search, which would look anywhere.
pub fn candidates() -> Vec<PathBuf> {
    let named = astarot_app_identity::env::OPENVR_API.value_os().map(PathBuf::from);
    let executable_dir = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    candidates_from(named, executable_dir.as_deref(), SHIPPED_LIBRARY.get())
}

/// [`candidates`] from its inputs.
fn candidates_from(named: Option<PathBuf>, executable_dir: Option<&Path>, shipped: Option<&PathBuf>) -> Vec<PathBuf> {
    named
        .into_iter()
        .chain(executable_dir.map(|dir| dir.join(library_name())))
        .chain(shipped.cloned())
        .chain(std::iter::once(PathBuf::from(library_name())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

    #[test]
    fn steamvr_is_told_by_its_server_as_well_as_its_status_window() {
        // A Steam Frame runs SteamVR without vrmonitor (#944).
        let names: Vec<&str> = STEAMVR_PROCESSES.iter().map(|name| name.trim_end_matches(".exe")).collect();
        assert_eq!(names, ["vrserver", "vrmonitor"]);
        assert_eq!(STEAMVR_PROCESSES.iter().all(|name| name.ends_with(".exe")), cfg!(windows));
    }

    #[derive(Default)]
    struct Fake {
        inits: AtomicUsize,
        shutdowns: AtomicUsize,
        refuse: AtomicI32,
    }

    impl Backend for Fake {
        fn init(&self) -> i32 {
            self.inits.fetch_add(1, Ordering::SeqCst);
            self.refuse.load(Ordering::SeqCst)
        }
        fn shutdown(&self) {
            self.shutdowns.fetch_add(1, Ordering::SeqCst);
        }
        fn interface(&self, _name: &str) -> Result<*const *const c_void, i32> {
            Ok(std::ptr::NonNull::dangling().as_ptr())
        }
    }

    fn registry() -> (&'static Registry, Arc<Fake>) {
        (Box::leak(Box::new(Registry::new())), Arc::new(Fake::default()))
    }

    fn take(registry: &'static Registry, fake: &Arc<Fake>) -> Result<Lease, Error> {
        let fake = Arc::clone(fake);
        registry.acquire(move || Ok(fake as Arc<dyn Backend>))
    }

    fn counts(fake: &Fake) -> (usize, usize) {
        (fake.inits.load(Ordering::SeqCst), fake.shutdowns.load(Ordering::SeqCst))
    }

    #[test]
    fn one_part_letting_go_keeps_the_other_connected() {
        let (registry, fake) = registry();
        let overlay = take(registry, &fake).unwrap();
        let ocr = take(registry, &fake).unwrap();
        assert_eq!(counts(&fake), (1, 0), "the second part shares the connection");
        drop(ocr);
        assert_eq!(counts(&fake), (1, 0), "the overlay still holds it");
        assert!(!overlay.closing());
        drop(overlay);
        assert_eq!(counts(&fake), (1, 1));
    }

    #[test]
    fn the_overlay_reconnecting_does_not_end_the_ocr_connection() {
        let (registry, fake) = registry();
        let ocr = take(registry, &fake).unwrap();
        let overlay = take(registry, &fake).unwrap();
        drop(overlay);
        let overlay = take(registry, &fake).unwrap();
        assert_eq!(counts(&fake), (1, 0));
        assert!(!ocr.closing());
        drop((ocr, overlay));
        assert_eq!(counts(&fake), (1, 1));
    }

    #[test]
    fn a_quit_makes_every_holder_let_go_before_a_new_connection() {
        let (registry, fake) = registry();
        let overlay = take(registry, &fake).unwrap();
        let ocr = take(registry, &fake).unwrap();
        overlay.end_connection();
        assert!(ocr.closing() && overlay.closing());
        drop(overlay);
        assert_eq!(take(registry, &fake).unwrap_err(), Error::Closing, "no lease on the old connection");
        assert_eq!(counts(&fake), (1, 0));
        drop(ocr);
        assert_eq!(counts(&fake), (1, 1));
        let fresh = take(registry, &fake).unwrap();
        assert_eq!(counts(&fake), (2, 1), "the next lease connects anew");
        assert!(!fresh.closing());
    }

    #[test]
    fn a_failed_init_holds_nothing_and_is_tried_again() {
        let (registry, fake) = registry();
        fake.refuse.store(108, Ordering::SeqCst);
        assert_eq!(take(registry, &fake).unwrap_err(), Error::Init(108));
        assert_eq!(counts(&fake), (1, 0), "no shutdown after a failed init");
        fake.refuse.store(0, Ordering::SeqCst);
        let lease = take(registry, &fake).unwrap();
        assert_eq!(counts(&fake), (2, 0));
        drop(lease);
        assert_eq!(counts(&fake), (2, 1));
    }

    #[test]
    fn a_missing_library_is_looked_for_again() {
        let registry: &'static Registry = Box::leak(Box::new(Registry::new()));
        assert_eq!(registry.acquire(|| Err(Error::LibraryNotFound)).unwrap_err(), Error::LibraryNotFound);
        let fake = Arc::new(Fake::default());
        let lease = take(registry, &fake).unwrap();
        assert_eq!(counts(&fake), (1, 0));
        drop(lease);
    }

    #[test]
    fn no_candidate_means_no_library() {
        let missing = std::env::temp_dir().join("astarot-openvr-client-test").join("no_such_openvr_api.dll");
        assert_eq!(load(&[missing]).err(), Some(Error::LibraryNotFound));
    }

    fn_table! {
        SYSTEM = "IVRSystem_023";
        HIDDEN_AREA_MESH = 33 => "getHiddenAreaMesh",
        #[cfg(any())]
        NEVER_BUILT = 34 => "getControllerState",
    }

    #[test]
    fn a_table_lists_every_position_with_its_function() {
        assert_eq!(HIDDEN_AREA_MESH, 33);
        assert_eq!(SYSTEM.interface, "IVRSystem_023");
        assert_eq!(SYSTEM.functions, [(33, "getHiddenAreaMesh"), (34, "getControllerState")], "a position left out of the build is listed too");
    }

    #[test]
    fn a_position_holding_another_function_is_named() {
        let mut names: Vec<String> = (0..35).map(|index| format!("function{index}")).collect();
        names[33] = "getHiddenAreaMesh".into();
        names[34] = "getControllerState".into();
        assert!(SYSTEM.mismatches(&names).is_empty());
        let wrong = FnTable { interface: "IVRSystem_023", functions: &[(33, "getControllerState"), (35, "getControllerState")] };
        assert_eq!(wrong.mismatches(&names), [
            "IVRSystem_023[33] is getHiddenAreaMesh, not getControllerState",
            "IVRSystem_023[35] is past the end of the table (35 functions), not getControllerState",
        ]);
    }

    #[test]
    fn the_reference_has_the_tables_the_crates_call() {
        // The crates parse it in their tests; here only that it was written and names the
        // versions they ask for.
        for interface in ["IVRSystem_023", "IVROverlay_028", "IVRApplications_007", "IVRRenderModels_006", "IVRCompositor_029"] {
            assert!(REFERENCE_FN_TABLES.contains(&format!("\"{interface}\": [")), "{interface}");
        }
    }

    /// What the runtime would write: `written` at the start of a buffer of `size` bytes.
    fn written(size: usize, written: &[u8]) -> StringBuffer {
        let mut buffer = StringBuffer::new(size);
        assert_eq!(buffer.size() as usize, size.max(1));
        assert!(written.len() <= size, "the runtime writes within the size it is told");
        unsafe { std::ptr::copy_nonoverlapping(written.as_ptr(), buffer.as_mut_ptr().cast::<u8>(), written.len()) };
        buffer
    }

    #[test]
    fn a_string_ended_within_the_buffer_is_read_up_to_its_end() {
        let buffer = written(16, b"steam.app.438100");
        assert_eq!(buffer.c_str(), None, "16 bytes hold the text but not its NUL");
        let buffer = written(32, b"steam.app.438100\0rest");
        assert_eq!(buffer.c_str().map(CStr::to_bytes), Some(&b"steam.app.438100"[..]));
        assert_eq!(buffer.text(), "steam.app.438100");
        assert_eq!(StringBuffer::new(8).text(), "");
    }

    #[test]
    fn a_string_not_ended_within_the_buffer_is_never_read_past_it() {
        let buffer = written(8, b"overflow");
        assert_eq!(buffer.c_str(), None, "nothing to hand back to the runtime");
        assert_eq!(buffer.text(), "overflow");
        // Bytes that are not UTF-8 do not stop the read either.
        assert_eq!(written(3, &[b'a', 0xff, b'b']).text(), "a\u{fffd}b");
    }

    #[test]
    fn a_buffer_is_never_empty_and_can_grow() {
        let mut buffer = StringBuffer::new(0);
        assert_eq!(buffer.size(), 1);
        assert_eq!(buffer.c_str().map(CStr::to_bytes), Some(&b""[..]));
        buffer.resize(300);
        assert_eq!(buffer.size(), 300);
        assert_eq!(buffer.text(), "");
    }

    #[test]
    fn the_library_has_the_sdks_name() {
        assert_eq!(library_name(), if cfg!(windows) { "openvr_api.dll" } else { "libopenvr_api.so" });
    }

    #[test]
    fn the_process_looks_beside_its_executable_and_last_by_name() {
        let found = candidates();
        let beside = std::env::current_exe().unwrap().parent().unwrap().join(library_name());
        assert!(found.contains(&beside), "{found:?}");
        assert_eq!(found.last(), Some(&PathBuf::from(library_name())), "the system's search comes last");
    }

    #[test]
    fn the_variable_then_beside_the_executable_then_the_shipped_library_then_the_name() {
        let named = PathBuf::from("/override/openvr_api.dll");
        let app = Path::new("/app");
        let shipped = PathBuf::from("/app/_internal/openvr/libopenvr_api_64.dll");
        let (beside, bare) = (app.join(library_name()), PathBuf::from(library_name()));
        assert_eq!(candidates_from(Some(named.clone()), Some(app), Some(&shipped)), [named.clone(), beside.clone(), shipped.clone(), bare.clone()]);
        assert_eq!(candidates_from(None, Some(app), Some(&shipped)), [beside.clone(), shipped.clone(), bare.clone()]);
        assert_eq!(candidates_from(None, None, Some(&shipped)), [shipped, bare.clone()]);
        assert_eq!(candidates_from(Some(named.clone()), Some(app), None), [named, beside, bare.clone()]);
        assert_eq!(candidates_from(None, None, None), [bare]);
    }

    #[test]
    fn the_library_found_is_loaded_once_and_kept() {
        let registry: &'static Registry = Box::leak(Box::new(Registry::new()));
        let fake = Arc::new(Fake::default());
        let loads = AtomicUsize::new(0);
        let loader = || {
            loads.fetch_add(1, Ordering::SeqCst);
            Ok(Arc::clone(&fake) as Arc<dyn Backend>)
        };
        // A check every few seconds loads nothing after the first.
        for _ in 0..3 {
            registry.load(loader).unwrap();
        }
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        // A lease uses the library loaded and connects only then.
        let lease = registry.acquire(loader).unwrap();
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        assert_eq!(counts(&fake), (1, 0), "loading connects nothing");
        drop(lease);
        assert_eq!(counts(&fake), (1, 1));
        registry.load(loader).unwrap();
        assert_eq!(loads.load(Ordering::SeqCst), 1, "the library stays after the connection ends");
    }

    #[test]
    fn a_library_not_found_by_a_check_is_looked_for_again() {
        let registry: &'static Registry = Box::leak(Box::new(Registry::new()));
        let looks = AtomicUsize::new(0);
        let missing = || {
            looks.fetch_add(1, Ordering::SeqCst);
            Err(Error::LibraryNotFound)
        };
        assert_eq!(registry.load(missing), Err(Error::LibraryNotFound));
        assert_eq!(registry.load(missing), Err(Error::LibraryNotFound));
        assert_eq!(looks.load(Ordering::SeqCst), 2);
        let fake = Arc::new(Fake::default());
        registry.load(|| Ok(Arc::clone(&fake) as Arc<dyn Backend>)).unwrap();
        assert_eq!(registry.load(missing), Ok(()));
        assert_eq!(looks.load(Ordering::SeqCst), 2, "found once, not looked for again");
    }
}
