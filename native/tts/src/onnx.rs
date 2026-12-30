//! ADR-046 local experiment. No downloads or general text frontend.
//! Only the reviewed graphs and fixed stage-one inputs can enter ORT.
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use ort::session::{RunOptions, Session};
use ort::value::Tensor;
use sha2::{Digest, Sha256};

use crate::playback::Frames;
use crate::scheduler::Synthesizer;
use crate::settings::SpeechRequest;
use crate::{AudioFrame, CancelToken, Code, SpeechError, SynthesisOptions, TtsError};

pub const ENGINE: &str = "onnx_tts";
const FAILED: SpeechError = SpeechError::new(Code::TtsEngineSynthesisFailed);
const NOT_READY: SpeechError = SpeechError::new(Code::TtsEngineNotReady);

struct Voice {
    id: &'static str,
    tag: &'static str,
    graph: &'static str,
    digest: &'static str,
    phase: Option<(&'static str, &'static str)>,
}

const VOICES: [Voice; 4] = [
    Voice {
        id: "onnx:suqing-zh-CN",
        tag: "zh",
        graph: "f16.onnx",
        digest: "161ff71ca1921a8573cceb25f3d1d4fe3f87e2fce5149e17b8e7c337a36f6b66",
        phase: Some(("raw/f16.onnxphase", "44e614abc51794e53df1bbbe87a4377de2d631d9b59720c29e469d769c15ae9d")),
    },
    Voice {
        id: "onnx:k2-ja",
        tag: "ja",
        graph: "ja.onnx",
        digest: "0d1d56b7b4fd0e8c925b43e473e3cde9a0f9b627ea7205220e3262c6ca88ce4c",
        phase: Some(("raw/ja.onnxphase", "f3ac417323e9d8cb5334c0a580b107847a520a21cca08de7f6d72c91b71904e4")),
    },
    Voice { id: "onnx:k2-en-US", tag: "en", graph: "tv/en/onnx/int4.onnx", digest: "1a8fe5d96ec7ca7d4e587cfc52e2805448a5477886dffd2686e58cf6d849e273", phase: None },
    Voice { id: "onnx:k2-zh-CN", tag: "zh", graph: "tv/zh/onnx/int4.onnx", digest: "2108970f841e2d30ce454702fafecade16bc786fb0414b562d7f3dc62b174cbe", phase: None },
];

pub(crate) fn index(id: &str, tag: &str) -> Option<usize> {
    VOICES.iter().position(|v| v.id == id && v.tag == tag)
}

type Phones = (&'static [i64], &'static [i64]);

fn phones(id: &str, sentence: &str) -> Option<Phones> {
    Some(match (id, sentence) {
        ("onnx:suqing-zh-CN", "你好") => (&[1, 19, 37, 23, 42, 2], &[0, 0, 2, 0, 3, 0]),
        ("onnx:suqing-zh-CN", "你好世界") => (&[1, 19, 37, 23, 42, 29, 70, 24, 45, 2], &[0, 0, 2, 0, 3, 0, 4, 0, 4, 0]),
        ("onnx:k2-ja", "こんにちは") => (&[1, 18, 12, 35, 24, 9, 38, 9, 31, 8, 2], &[0, 1, 1, 2, 2, 2, 2, 2, 2, 2, 0]),
        ("onnx:k2-ja", "ありがとう") => (&[1, 8, 30, 9, 19, 8, 22, 12, 12, 2], &[0, 1, 2, 2, 3, 3, 1, 1, 1, 0]),
        ("onnx:k2-en-US", "Hello, world") => (&[1, 31, 43, 35, 62, 5, 38, 58, 35, 20, 8, 2], &[0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0]),
        ("onnx:k2-zh-CN", "你好，世界") => (&[1, 23, 104, 27, 65, 5, 33, 106, 28, 116, 8, 2], &[0; 12]),
        _ => return None,
    })
}

fn verified(path: &Path, digest: &str) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(22_000_000).read_to_end(&mut bytes).ok()?;
    (Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect::<String>() == digest).then_some(bytes)
}

// The pinned fixture includes three i64 header fields followed by its dimensions.
fn fixture(path: &Path, digest: &str, shape: &[usize]) -> Option<Tensor<f32>> {
    let bytes = verified(path, digest)?;
    let values: Vec<_> = bytes.get(24 + 8 * shape.len()..)?.chunks_exact(4).map(|v| f32::from_le_bytes(v.try_into().unwrap())).collect();
    Tensor::from_array((shape.to_vec(), values)).ok()
}

struct Loaded {
    session: Session,
    phase: Option<Tensor<f32>>,
    noise: Arc<Tensor<f32>>,
}

impl Loaded {
    fn open(root: &Path, voice: &Voice, noise: Arc<Tensor<f32>>) -> Option<Self> {
        let graph = verified(&root.join(voice.graph), voice.digest)?;
        let phase = match voice.phase {
            Some((file, digest)) => Some(fixture(&root.join(file), digest, &[1, 6003, 257])?),
            None => None,
        };
        let session = Session::builder(astarot_onnx_runtime::environment().ok()?).ok()?.with_intra_threads(1).ok()?.commit_from_memory(&graph).ok()?;
        Some(Self { session, phase, noise })
    }

    fn run(&mut self, (ids, stress): Phones, options: &RunOptions) -> ort::Result<Vec<u8>> {
        let tokens = Tensor::from_array(([1, ids.len()], ids.to_vec()))?;
        let stress = Tensor::from_array(([1, stress.len()], stress.to_vec()))?;
        let out = if let Some(phase) = &self.phase {
            self.session.run_with_options(ort::inputs!["tokens"=>tokens,"stress"=>stress,"noise"=>self.noise.as_ref(),"phase"=>phase], options)?
        } else {
            self.session.run_with_options(
                ort::inputs!["tokens"=>tokens,"stress"=>stress,"noise"=>self.noise.as_ref(),
                "voice"=>Tensor::from_array(([1],vec![0i64]))?,
                "speed"=>Tensor::from_array(([1],vec![1f32]))?,
                "pitch_range"=>Tensor::from_array(([1],vec![1f32]))?,
                "pitch_shift"=>Tensor::from_array(([1],vec![0f32]))?],
                options,
            )?
        };
        let (_, wave) = out[0].try_extract_tensor::<f32>()?;
        if wave.is_empty() || wave.iter().any(|x| !x.is_finite()) {
            return Err(ort::Error::new("Invalid waveform"));
        }
        let peak = wave.iter().fold(1f32, |p, x| p.max(x.abs()));
        Ok(wave.iter().flat_map(|x| ((x / peak * 32767.).round() as i16).to_le_bytes()).collect())
    }
}

type Slot = OnceLock<Mutex<Loaded>>;

#[derive(Clone, Default)]
pub struct LocalVoices {
    slots: Arc<[Slot; VOICES.len()]>,
    closing: Arc<AtomicBool>,
    worker: Arc<Mutex<Option<std::thread::JoinHandle<()>>>>,
}

impl LocalVoices {
    pub fn ready(&self, id: &str, tag: &str) -> bool {
        index(id, tag).is_some_and(|i| self.slots[i].get().is_some())
    }

    pub fn preload(changed: impl Fn() + Send + 'static) -> Self {
        let voices = Self::default();
        if let Some(root) = std::env::var_os(astarot_app_identity::env::ONNX_TTS_DIR).filter(|s| !s.is_empty()) {
            let worker = voices.clone();
            *voices.worker.lock().unwrap() = std::thread::Builder::new().name("tts-preload".into()).spawn(move || worker.prepare(Path::new(&root), changed)).ok();
        }
        voices
    }

    /// Finish the current ORT load before the process tears down the shared environment.
    pub fn close(&self) {
        self.closing.store(true, Ordering::Release);
        if let Some(worker) = self.worker.lock().unwrap().take() {
            let _ = worker.join();
        }
    }

    fn prepare(&self, root: &Path, changed: impl Fn()) {
        if astarot_onnx_runtime::environment().is_err() {
            return;
        }
        let Some(noise) = fixture(&root.join("raw/ja.onnxnoise"), "6b77fb4627bd2cbacf9d6756a82413d7676614389a574c1328ab8cc6631dc862", &[1, 768000]) else {
            return;
        };
        let noise = Arc::new(noise);
        for (slot, voice) in self.slots.iter().zip(&VOICES) {
            if self.closing.load(Ordering::Acquire) {
                break;
            }
            if let Some(model) = Loaded::open(root, voice, noise.clone()) {
                let _ = slot.set(Mutex::new(model));
                changed();
            }
        }
    }
}

impl Synthesizer for LocalVoices {
    fn synthesize_stream(&self, request: &SpeechRequest, token: &CancelToken, _: &SynthesisOptions) -> Result<Frames, TtsError> {
        token.check()?;
        let i = index(&request.voice, request.language).ok_or(FAILED)?;
        self.slots[i].get().ok_or(NOT_READY)?;
        let mut sentences = Vec::new();
        for s in request.text.split(['。', '！', '？', '.', '!', '?', '\n']).map(str::trim).filter(|s| !s.is_empty()) {
            if sentences.len() == 32 {
                return Err(FAILED.into());
            }
            sentences.push(phones(&request.voice, s).ok_or(FAILED)?);
        }
        if sentences.is_empty() {
            return Err(FAILED.into());
        }
        let slots = self.slots.clone();
        let token = token.clone();
        Ok(Box::new(sentences.into_iter().map(move |input| {
            token.check()?;
            let mut model = slots[i].get().ok_or(NOT_READY)?.try_lock().map_err(|_| NOT_READY)?;
            let run = cancellable_run(&token)?;
            token.check()?;
            let pcm = model.run(input, &run);
            token.check()?;
            AudioFrame::mono(pcm.map_err(|_| FAILED)?, 24000).map_err(|_| FAILED)
        })))
    }
}

fn cancellable_run(token: &CancelToken) -> Result<Arc<RunOptions>, SpeechError> {
    let run = Arc::new(RunOptions::new().map_err(|_| FAILED)?);
    let active = Arc::downgrade(&run);
    token.register(move || {
        if let Some(run) = active.upgrade() {
            let _ = run.terminate();
        }
    });
    Ok(run)
}

#[cfg(test)]
mod tests;
