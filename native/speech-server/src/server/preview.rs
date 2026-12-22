//! A microphone preview is a dependent of one ready ASR run, never a public profile.
//! It has no slot that Listening, recording VAD or a later run could acquire.
use super::*;
use crate::devices::{not_a_compute_gpu, read_device_rows, start_devices};
use crate::settings::is_named_gpu;

// After loading the ordinary model allow space for its working buffers as well as the
// second model and its buffers. This admission check cannot reserve memory on the GPU.
// Measured 2026-12-20 with speech.cpp 0.20.0 and Haas-ja v1.5 Q8_0: the two processes
// peaked together at 5,562 MiB, and the whole GPU grew by 4,855 MiB from just after the
// ordinary model was ready. Freeing exactly 5 GiB would have left 265 MiB, and combining
// the maxima of separate runs came up about 770 MiB short, so the line is 6.5 GiB. Below
// it the preview never starts and the ordinary recognizer keeps showing its own partials.
const MIN_FREE: u64 = 13 << 29;
const MODEL: &str = "Haas-ja-v1.5";

/// The exclusive microphone owner's handle. Dropping it requests shutdown even on
/// an early return. The parent retains the child until cleanup has been confirmed.
pub struct PreviewServer(Arc<SpeechServer>);

impl PreviewServer {
    pub fn memory_refusal(&self) -> Option<PreviewMemoryRefusal> {
        self.0.inner.shared.lock().unwrap().preview_refusal
    }

    pub fn health(&self) -> Health {
        self.0.health()
    }

    pub fn pid(&self) -> Option<u32> {
        self.0.pid()
    }

    pub fn stop(&self) {
        self.0.stop();
    }

    pub fn close(&self, timeout: Duration) -> bool {
        self.0.close(timeout)
    }
}

impl Drop for PreviewServer {
    fn drop(&mut self) {
        self.stop();
    }
}

impl SpeechServer {
    pub(crate) fn start_preview(&self) -> Result<PreviewServer, Code> {
        let mut shared = self.inner.shared.lock().unwrap();
        if shared.health.state != State::Ready || self.inner.stopping() {
            return Err(Code::SpeechServerNotReady);
        }
        let device = shared.preview_device.as_ref().ok_or(Code::SpeechServerDeviceFailed)?;
        if shared.options.device != "auto" && shared.options.device != "gpu" && shared.options.device != *device {
            return Err(Code::SpeechServerDeviceFailed);
        }
        if let Some(old) = &shared.preview {
            // A duplicate request must never stop a live preview.
            if matches!(old.health().state, State::Preparing | State::Ready) || !old.close(Duration::ZERO) {
                return Err(Code::SpeechServerBusy);
            }
        }
        let options = StartOptions {
            model: shared.options.model.clone(),
            vad_model: shared.options.vad_model.clone(),
            device: device.clone(),
            ..StartOptions::default()
        };
        let mut launch = self.inner.launch.clone();
        if let Some(held) = launch.slow_preview_end.take() {
            launch.slow_end = Some(held);
        }
        let child = Arc::new(Self::with_preview_device(
            Profile::Asr,
            options,
            launch,
            Hooks::default(),
            Some(device.clone()),
        ));
        child.start()?;
        shared.preview = Some(child.clone());
        Ok(PreviewServer(child))
    }
}

impl Inner {
    pub(super) fn preview_devices(&self, binary: &std::path::Path) -> Option<Vec<Value>> {
        let query = start_devices(binary, &self.launch.environment, true)?;
        // The query owns the child slot before serve starts. Running::wait asks
        // the child to exit on cancellation but does not promise it was reaped.
        // On any error leave its handle for the same cleanup as a failed serve.
        self.shared.lock().unwrap().child = Some(query.child().clone());
        let rows = read_device_rows(query, &|| self.stopping())?;
        self.shared.lock().unwrap().child = None;
        Some(rows)
    }
}

/// `ready` has already checked the exact set of tasks. Still reject ambiguous rows
/// here so a change to that contract cannot silently make an unknown device eligible.
pub(super) fn model_device(rows: &[Value], streaming: bool) -> Option<&str> {
    let mut recognition = rows.iter().filter(|row| row["speech"]["task"] == "recognition");
    let row = recognition.next()?;
    if recognition.next().is_some() || row["id"] != MODEL {
        return None;
    }
    if streaming {
        // speech.cpp 0.20 lists overrides in defaults and model defaults in speech.options.
        let context = match row["defaults"].get("right_context_ms") {
            Some(value) => value.as_u64()?,
            None => {
                let mut options = row["speech"]["options"].as_array()?.iter().filter(|o| o["name"] == "right_context_ms");
                let option = options.next()?;
                if options.next().is_some() || option["type"] != "int" {
                    return None;
                }
                option["default"].as_u64()?
            }
        };
        if row["defaults"]["chunk_size_ms"] != 160 || context != 640 {
            return None;
        }
    }
    row["speech"]["device"].as_str().filter(|name| is_named_gpu(name))
}

pub(super) fn check_memory(rows: &[Value], device: &str) -> Result<(), Code> {
    let mut matches = rows.iter().filter(|row| row["name"] == device);
    let invalid = Code::SpeechServerDeviceFailed;
    let row = matches.next().ok_or(invalid)?;
    if matches.next().is_some()
        || row["kind"] != "gpu"
        || !row["description"].as_str().is_some_and(|s| !s.trim().is_empty() && !not_a_compute_gpu(s))
    {
        return Err(invalid);
    }
    let free = row["memory_free"].as_u64().ok_or(invalid)?;
    let total = row["memory_total"].as_u64().ok_or(invalid)?;
    if free > total {
        return Err(invalid);
    }
    if free < MIN_FREE {
        return Err(Code::SpeechServerOutOfMemory);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn speech_020_reports_the_implicit_right_context_in_options() {
        let mut row = json!({"id":MODEL,"defaults":{"chunk_size_ms":160},"speech":{
            "task":"recognition","device":"Vulkan0",
            "options":[{"name":"right_context_ms","type":"int","default":640}]}});
        assert_eq!(model_device(&[row.clone()], true), Some("Vulkan0"));
        row["speech"]["options"][0]["default"] = json!(320);
        assert_eq!(model_device(&[row], true), None);
    }

    #[test]
    fn only_the_unique_loaded_haas_recognizer_names_a_device() {
        let vad = json!({"id":"vad","speech":{"task":"detection","device":"CPU"}});
        let mut row = json!({"id":MODEL,"speech":{"task":"recognition","device":"Vulkan0"},
            "defaults":{"chunk_size_ms":160,"right_context_ms":640}});
        for weight in ["Q8_0", "F16", "Q6_K", "Q5_K", "Q4_K"] {
            row["speech"]["weight_type"] = json!(weight);
            assert_eq!(model_device(&[vad.clone(), row.clone()], true), Some("Vulkan0"));
        }
        assert_eq!(model_device(&[row.clone(), row.clone()], false), None);
        for device in [json!("CPU"), json!("unknown"), Value::Null] {
            let mut other = row.clone();
            other["speech"]["device"] = device;
            assert_eq!(model_device(&[other], false), None);
        }
        for id in ["Haas-ja-v1.0", "other"] {
            let mut other = row.clone();
            other["id"] = json!(id);
            assert_eq!(model_device(&[other], false), None);
        }
        for key in ["chunk_size_ms", "right_context_ms"] {
            let mut other = row.clone();
            other["defaults"][key] = Value::Null;
            assert_eq!(model_device(&[other], true), None);
        }
    }

    #[test]
    fn free_memory_must_be_known_on_the_same_discrete_gpu() {
        let gpu = json!({"name":"Vulkan1","kind":"gpu","description":"device",
            "memory_total":8_u64 << 30, "memory_free":MIN_FREE});
        let check = |row| check_memory(&[row], "Vulkan1");
        assert_eq!(check(gpu.clone()), Ok(()));
        let bad = Err(Code::SpeechServerDeviceFailed);
        assert_eq!(check_memory(&[gpu.clone(), gpu.clone()], "Vulkan1"), bad);
        for (key, value) in [
            ("name", json!("Vulkan0")),
            ("kind", json!("igpu")),
            ("kind", Value::Null),
            ("description", json!("llvmpipe")),
            ("memory_free", Value::Null),
            ("memory_total", json!(1)),
            ("memory_free", json!(-1)),
        ] {
            let mut other = gpu.clone();
            other[key] = value;
            assert_eq!(check(other), bad);
        }
        let mut low = gpu;
        low["memory_free"] = json!(MIN_FREE - 1);
        assert_eq!(check(low), Err(Code::SpeechServerOutOfMemory));
    }
}
