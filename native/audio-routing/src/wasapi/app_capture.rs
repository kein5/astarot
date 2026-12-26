//! Per-application speaker capture on Windows through WASAPI Process Loopback
//! (`ActivateAudioInterfaceAsync` with `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK`, Windows 10 2004+).
//!
//! Captures the target process and its entire descendant process tree
//! (`PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE`). When the target application is not
//! running, exits, or restarts, the capture transitions to [`AppCaptureState::WaitingForApp`],
//! delivers silence when `fill_silence` is enabled, and reattaches automatically without ever
//! falling back to whole-device loopback.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows::core::{implement, Interface, HRESULT, PWSTR};
use windows::Win32::Foundation::{CloseHandle, E_NOINTERFACE, E_NOTIMPL, HANDLE, S_OK, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    eRender, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
    IAudioCaptureClient, IAudioClient, IAudioSessionControl2, IAudioSessionManager2,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
    WAVEFORMATEX, WAVE_FORMAT_PCM,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{IAgileObject, IAgileObject_Impl, BLOB, CLSCTX_ALL};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};
use windows::Win32::System::Variant::VT_BLOB;

use astarot_error_codes::{Detail, DiagnosticCause};

use super::capture::{DeviceFormat, DeviceStart};
use super::{enumerator, named, Com};
use crate::app_capture::{
    deduplicate_apps, label_from_executable, normalize_executable, resolve_target_pid,
    AppCaptureState, AppCaptureStatus, ProcessEntry, RunningAudioApp, SpeakerApp,
};
use crate::code::Code;
use crate::error::{Error, Result};
use crate::sync::{audio_op_lock, Worker};

const ORIGIN: &str = "audio_routing.wasapi_app_capture";

/// Process loopback captures at an explicit PCM format (`GetMixFormat` is unsupported on
/// `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK`).
pub const APP_LOOPBACK_FORMAT: DeviceFormat = DeviceFormat { rate: 48000, channels: 2 };
const BUFFER_DURATION: i64 = 1_000_000; // 100 ms
const ACTIVATE_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(500);
const SILENCE_AFTER: Duration = Duration::from_millis(60);
const MAX_SILENCE: Duration = Duration::from_secs(1);

fn com_failed(code: Code, reason: &'static str, error: windows::core::Error) -> Error {
    Error::caused(code, DiagnosticCause::new(ORIGIN, reason).with(Detail::OsError(error.code().0)))
}

fn hresult_failed(code: Code, reason: &'static str, hr: HRESULT) -> Error {
    Error::caused(code, DiagnosticCause::new(ORIGIN, reason).with(Detail::OsError(hr.0)))
}

fn silence_bytes(gap: Duration, format: DeviceFormat) -> usize {
    let frames = (gap.min(MAX_SILENCE).as_secs_f64() * f64::from(format.rate)) as usize;
    frames * usize::from(format.channels) * 2
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Queries the executable basename of a process by PID.
fn process_executable(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let _guard = OwnedHandle(handle);
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe { QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
    let path = OsString::from_wide(&buf[..len as usize]).to_string_lossy().into_owned();
    normalize_executable(&path)
}

/// Lists all processes visible via ToolHelp snapshot.
fn enumerate_processes() -> Vec<ProcessEntry> {
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let _guard = OwnedHandle(snapshot);
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut out = Vec::new();
    if unsafe { Process32FirstW(snapshot, &mut entry) }.is_err() {
        return out;
    }
    loop {
        let nul = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        let name = OsString::from_wide(&entry.szExeFile[..nul]).to_string_lossy().into_owned();
        if let Some(executable) = normalize_executable(&name) {
            out.push(ProcessEntry {
                pid: entry.th32ProcessID,
                parent_pid: entry.th32ParentProcessID,
                executable,
            });
        }
        if unsafe { Process32NextW(snapshot, &mut entry) }.is_err() {
            break;
        }
    }
    out
}

/// Collects `(pid, optional display name)` for active audio sessions across all active render devices.
fn enumerate_audio_sessions() -> Result<Vec<(u32, String)>> {
    let enumerator = enumerator()?;
    let devices = named(&enumerator, eRender)?;
    let own_pid = std::process::id();
    let mut sessions = Vec::new();
    for (_, _, device) in devices {
        let Ok(manager) = (unsafe { device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) }) else {
            continue;
        };
        let Ok(list) = (unsafe { manager.GetSessionEnumerator() }) else {
            continue;
        };
        let Ok(count) = (unsafe { list.GetCount() }) else {
            continue;
        };
        for idx in 0..count {
            let Ok(ctrl) = (unsafe { list.GetSession(idx) }) else {
                continue;
            };
            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                continue;
            };
            if unsafe { ctrl2.IsSystemSoundsSession() } == S_OK {
                continue;
            }
            let Ok(pid) = (unsafe { ctrl2.GetProcessId() }) else {
                continue;
            };
            if pid == 0 || pid == own_pid {
                continue;
            }
            let display = unsafe { ctrl2.GetDisplayName() }
                .ok()
                .and_then(|pwstr| {
                    let s = unsafe { pwstr.to_string() }.ok();
                    unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const _)) };
                    s
                })
                .filter(|s| !s.trim().is_empty() && !s.trim_start().starts_with('@'))
                .unwrap_or_default();
            sessions.push((pid, display));
        }
    }
    Ok(sessions)
}

/// Lists applications currently holding WASAPI render audio sessions, excluding ASTAROT itself.
pub fn list_audio_apps() -> Result<Vec<RunningAudioApp>> {
    let _com = Com::init()?;
    let _lock = audio_op_lock().lock();
    let sessions = enumerate_audio_sessions()?;
    let mut raw = Vec::new();
    for (pid, display) in sessions {
        let Some(executable) = process_executable(pid) else {
            continue;
        };
        let label = if display.is_empty() { label_from_executable(&executable) } else { display };
        raw.push(RunningAudioApp { executable, label, active_streams: 1 });
    }
    Ok(deduplicate_apps(raw, true))
}

#[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
struct ActivationHandler {
    done: Arc<(Mutex<bool>, Condvar)>,
}

impl IAgileObject_Impl for ActivationHandler_Impl {}

impl IActivateAudioInterfaceCompletionHandler_Impl for ActivationHandler_Impl {
    fn ActivateCompleted(&self, _operation: windows::core::Ref<'_, IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        let (lock, cv) = &*self.done;
        let mut ready = lock.lock().unwrap_or_else(|e| e.into_inner());
        *ready = true;
        cv.notify_all();
        Ok(())
    }
}

struct ProcessLoopbackStream {
    client: IAudioClient,
    reader: IAudioCaptureClient,
    format: DeviceFormat,
    process: Option<OwnedHandle>,
}

fn activate_process_loopback(pid: u32, gate: &DeviceStart, stop: &AtomicBool) -> Result<ProcessLoopbackStream> {
    let done = Arc::new((Mutex::new(false), Condvar::new()));
    let handler: IActivateAudioInterfaceCompletionHandler = ActivationHandler { done: Arc::clone(&done) }.into();

    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    let prop = PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                        pBlobData: (&mut params as *mut AUDIOCLIENT_ACTIVATION_PARAMS).cast::<u8>(),
                    },
                },
            }),
        },
    };

    let operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&prop as *const PROPVARIANT),
            &handler,
        )
    }
    .map_err(|err| {
        let code = if err.code() == E_NOTIMPL || err.code() == E_NOINTERFACE {
            Code::AsrCaptureAppLoopbackUnsupported
        } else {
            Code::AsrCaptureStreamCreateFailed
        };
        com_failed(code, "activate_process_loopback_failed", err)
    })?;

    let (lock, cv) = &*done;
    let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let (guard, _) = cv
        .wait_timeout_while(guard, ACTIVATE_TIMEOUT, |ready| !*ready && !stop.load(Ordering::SeqCst))
        .unwrap_or_else(|e| e.into_inner());
    if !*guard {
        return Err(Error::new(Code::AsrCaptureStartTimeout));
    }
    drop(guard);

    let mut activate_hr = HRESULT(0);
    let mut unknown = None;
    unsafe { operation.GetActivateResult(&mut activate_hr, &mut unknown) }
        .map_err(|err| com_failed(Code::AsrCaptureStreamCreateFailed, "get_activate_result_failed", err))?;
    if activate_hr.is_err() {
        let code = if activate_hr == E_NOTIMPL || activate_hr == E_NOINTERFACE {
            Code::AsrCaptureAppLoopbackUnsupported
        } else {
            Code::AsrCaptureStreamCreateFailed
        };
        return Err(hresult_failed(code, "activate_result_failed", activate_hr));
    }
    let client: IAudioClient = unknown
        .ok_or_else(|| Error::new(Code::AsrCaptureStreamCreateFailed))?
        .cast()
        .map_err(|err| com_failed(Code::AsrCaptureStreamCreateFailed, "cast_audio_client_failed", err))?;

    let format = APP_LOOPBACK_FORMAT;
    let wfx = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: format.channels,
        nSamplesPerSec: format.rate,
        nAvgBytesPerSec: format.rate * 2 * u32::from(format.channels),
        nBlockAlign: 2 * format.channels,
        wBitsPerSample: 16,
        cbSize: 0,
    };

    let reader: IAudioCaptureClient = unsafe {
        client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, BUFFER_DURATION, 0, &wfx, None)
            .map_err(|err| com_failed(Code::AsrCaptureStreamCreateFailed, "initialize_failed", err))?;
        let reader: IAudioCaptureClient = client
            .GetService()
            .map_err(|err| com_failed(Code::AsrCaptureStreamCreateFailed, "get_service_failed", err))?;
        gate.run(stop, || {
            client
                .Start()
                .map_err(|err| com_failed(Code::AsrCaptureStreamCreateFailed, "start_failed", err))
        })?;
        reader
    };

    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.ok().map(OwnedHandle);
    Ok(ProcessLoopbackStream { client, reader, format, process })
}

fn process_exited(handle: &Option<OwnedHandle>) -> bool {
    handle.as_ref().is_some_and(|h| unsafe { WaitForSingleObject(h.0, 0) } == WAIT_OBJECT_0)
}

fn read_packets(stream: &ProcessLoopbackStream, on_audio: &mut dyn FnMut(&[u8]) -> bool) -> Result<Option<bool>> {
    let block = usize::from(stream.format.channels) * 2;
    let mut delivered = false;
    unsafe {
        loop {
            let packet = stream
                .reader
                .GetNextPacketSize()
                .map_err(|err| com_failed(Code::AsrCaptureStreamDisconnected, "get_next_packet_size_failed", err))?;
            if packet == 0 {
                return Ok(Some(delivered));
            }
            let mut data = std::ptr::null_mut();
            let mut frames = 0u32;
            let mut flags = 0u32;
            stream
                .reader
                .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                .map_err(|err| com_failed(Code::AsrCaptureStreamDisconnected, "get_buffer_failed", err))?;
            let bytes = frames as usize * block;
            let pcm = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                vec![0; bytes]
            } else {
                std::slice::from_raw_parts(data, bytes).to_vec()
            };
            stream
                .reader
                .ReleaseBuffer(frames)
                .map_err(|err| com_failed(Code::AsrCaptureStreamDisconnected, "release_buffer_failed", err))?;
            delivered = true;
            if !on_audio(&pcm) {
                return Ok(None);
            }
        }
    }
}

/// Running Windows per-application process-loopback capture.
pub struct WasapiAppCapture {
    stop: Arc<AtomicBool>,
    status: AppCaptureStatus,
    worker: Option<Worker>,
}

impl WasapiAppCapture {
    pub fn start_guarded(
        target: SpeakerApp,
        fill_silence: bool,
        open_timeout: Duration,
        mut on_audio: Box<dyn FnMut(&[u8], DeviceFormat) -> bool + Send>,
        mut on_error: Box<dyn FnMut(&Error) + Send>,
        gate: DeviceStart,
    ) -> Result<(Self, DeviceFormat)> {
        let stop = Arc::new(AtomicBool::new(false));
        let status = AppCaptureStatus::new(AppCaptureState::WaitingForApp);
        let flag = stop.clone();
        let worker_status = status.clone();
        let opening = gate.clone();
        let (opened, started) = mpsc::channel();

        let worker = Worker::spawn("astarot-wasapi-app-capture", move || {
            let _com = match Com::init() {
                Ok(com) => com,
                Err(error) => {
                    let _ = opened.send(Err(error));
                    return;
                }
            };
            let _ = opened.send(Ok(APP_LOOPBACK_FORMAT));

            let own_pid = std::process::id();
            let format = APP_LOOPBACK_FORMAT;
            let silence_20ms = vec![0u8; silence_bytes(Duration::from_millis(20), format)];

            while !flag.load(Ordering::SeqCst) {
                let processes = enumerate_processes();
                let session_pids: Vec<u32> = enumerate_audio_sessions()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(pid, _)| pid)
                    .collect();
                let Some(pid) = resolve_target_pid(&processes, &session_pids, &target.executable, own_pid) else {
                    worker_status.set(AppCaptureState::WaitingForApp);
                    let wait_until = Instant::now() + POLL_INTERVAL;
                    while Instant::now() < wait_until && !flag.load(Ordering::SeqCst) {
                        if fill_silence && !on_audio(&silence_20ms, format) {
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    continue;
                };

                let stream = match activate_process_loopback(pid, &opening, &flag) {
                    Ok(stream) => stream,
                    Err(error) => {
                        if error.own() == Some(Code::AsrCaptureAppLoopbackUnsupported) {
                            if !flag.load(Ordering::SeqCst) {
                                on_error(&error);
                            }
                            return;
                        }
                        // Target process may have exited mid-activation; retry after a short pause.
                        worker_status.set(AppCaptureState::WaitingForApp);
                        let wait_until = Instant::now() + POLL_INTERVAL;
                        while Instant::now() < wait_until && !flag.load(Ordering::SeqCst) {
                            if fill_silence && !on_audio(&silence_20ms, format) {
                                return;
                            }
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        continue;
                    }
                };

                worker_status.set(AppCaptureState::Capturing);
                let mut last_audio = Instant::now();
                let mut stop_requested = false;

                while !flag.load(Ordering::SeqCst) {
                    if process_exited(&stream.process) {
                        break;
                    }
                    let mut deliver = |pcm: &[u8]| on_audio(pcm, format);
                    match read_packets(&stream, &mut deliver) {
                        Ok(Some(true)) => last_audio = Instant::now(),
                        Ok(Some(false)) => {
                            let gap = last_audio.elapsed();
                            if fill_silence && gap >= SILENCE_AFTER {
                                let silence = vec![0u8; silence_bytes(gap, format)];
                                last_audio = Instant::now();
                                if !on_audio(&silence, format) {
                                    stop_requested = true;
                                    break;
                                }
                            }
                        }
                        Ok(None) => {
                            stop_requested = true;
                            break;
                        }
                        Err(_) => {
                            // Stream invalidated (for example target exited or audio engine reset):
                            // break out to re-resolve instead of failing permanently.
                            break;
                        }
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }

                {
                    let _lock = audio_op_lock().lock();
                    let _ = unsafe { stream.client.Stop() };
                }
                drop(stream);
                if stop_requested {
                    return;
                }
            }
        })
        .map_err(|_| Error::new(Code::AsrCaptureFailed))?;

        let capture = Self { stop, status, worker: Some(worker) };
        let since = Instant::now();
        loop {
            let left = open_timeout.saturating_sub(since.elapsed());
            if left.is_zero() {
                return Err(Error::new(Code::AsrCaptureStartTimeout));
            }
            match started.recv_timeout(left.min(Duration::from_millis(10))) {
                Ok(result) => return result.map(|format| (capture, format)),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return Err(Error::new(Code::AsrCaptureStartTimeout)),
            }
        }
    }

    pub fn waiting_for_app(&self) -> bool {
        self.status.waiting_for_app()
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    pub fn stop(&mut self) -> bool {
        self.request_stop();
        self.worker.take().is_none_or(|worker| worker.join(Duration::from_secs(1)))
    }
}

impl Drop for WasapiAppCapture {
    fn drop(&mut self) {
        self.request_stop();
    }
}
