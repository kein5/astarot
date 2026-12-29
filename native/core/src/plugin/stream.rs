//! Explicit-start media sessions. No text or resident runner may launch these nodes.
use super::{
    Core, Entry, Fault, PluginCapability as Capability, Refusal,
    media::{Format, PipeFormat},
    params, text_runner,
};
use crate::controller::messages::plan::free_graph::FreeGraph;
use std::{
    io::{self, Read, Write},
    sync::{Arc, mpsc},
    time::Duration,
};

pub(super) const MEDIA_KINDS: &[(&str, Capability)] = &[
    ("audio.tts", Capability::Synthesis),
    ("audio.post", Capability::PostSpeech),
    ("audio.mic", Capability::LiveVoice),
    ("screen.region", Capability::WindowRegion),
    ("audio.recognize", Capability::AudioAi),
    ("audio.convert", Capability::AudioAi),
];

pub(crate) fn capability(kind: &str) -> Option<Capability> {
    MEDIA_KINDS.iter().find(|(name, _)| *name == kind).map(|(_, cap)| *cap)
}

mod effect;
mod inference;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod offline;
mod screen;

pub(super) fn isolate(
    command: &mut std::process::Command,
    exe: &std::path::Path,
) -> Result<(), Fault> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        use std::os::{fd::AsRawFd, unix::process::CommandExt};
        let file = std::fs::File::open(exe).map_err(|_| Fault::Permission)?;
        // SAFETY: restrict uses only stack storage and syscalls before exec.
        unsafe {
            command.pre_exec(move || offline::restrict(file.as_raw_fd()));
        }
        Ok(())
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    {
        let _ = (command, exe);
        Err(Fault::Permission)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Route {
    kind: String,
    virtual_mic: bool,
    setup: Vec<u8>,
}

pub(crate) fn route(g: &FreeGraph, id: &str, entry: &Entry) -> Result<Route, Refusal> {
    let find = |key: &str| g.nodes.iter().find(|n| n.id == key).ok_or(Refusal::Missing);
    let n = find(id)?;
    let setting = |key: &str| n.settings.get(key).and_then(|v| v.as_str());
    let m = &entry.manifest;
    let d = m
        .declared_node(setting("pluginNodeId").ok_or(Refusal::Program)?)
        .ok_or(Refusal::Program)?;
    if n.kind != "core.plugin"
        || m.kind != "media"
        || setting("pluginId") != Some(&m.id)
        || setting("command") != Some(&m.program)
        || setting("pluginRole") != Some(&d.kind)
        || !g.requires.plugins.contains(&entry.requirement())
    {
        return Err(Refusal::Program);
    }
    let mut inputs = g.edges.iter().filter(|e| e.to[0] == id);
    let input = inputs.next();
    if inputs.next().is_some() {
        return Err(Refusal::ManyInputs);
    }
    let mut outputs = g.edges.iter().filter(|e| e.from[0] == id);
    let output = outputs.next().ok_or(Refusal::NoOutput)?;
    if outputs.next().is_some() {
        return Err(Refusal::ManyOutputs);
    }
    if !output.is_enabled() || input.is_some_and(|e| !e.is_enabled()) {
        return Err(Refusal::Off);
    }
    let destination = find(&output.to[0])?;
    if destination.explicit_enabled() == Some(false) {
        return Err(Refusal::Off);
    }
    let target = destination.kind.as_str();
    let source = |port: &str| -> Result<&str, Refusal> {
        let edge = input.ok_or(Refusal::NoInput)?;
        if edge.from[1] != port || edge.to[1] != port {
            return Err(Refusal::Input);
        }
        let upstream = find(&edge.from[0])?;
        if upstream.explicit_enabled() == Some(false) {
            return Err(Refusal::Off);
        }
        Ok(upstream.kind.as_str())
    };
    let (port, approved) = match d.kind.as_str() {
        "screen.region" if input.is_none() => ("text", target == "core.caption"),
        "audio.convert" if source("audio")? == "core.mic" => ("audio", target == "core.rvc"),
        "audio.recognize" if source("audio")? == "core.mic" => ("text", target == "core.caption"),
        "audio.mic" if source("audio")? == "core.mic" => ("audio", target == "core.rvc"),
        "audio.post"
            if crate::controller::messages::plan::runtimes::is_speech(source("audio")?) =>
        {
            (
                "audio",
                matches!(target, "core.output" | "core.speaker_output"),
            )
        }
        "audio.tts" if source("text")? == "core.chat" => (
            "audio",
            matches!(target, "core.output" | "core.speaker_output"),
        ),
        _ => return Err(Refusal::Input),
    };
    if !approved || output.from[1] != port || output.to[1] != port {
        return Err(Refusal::Output);
    }
    let params = params::resolve_params(&d.params, n.settings.get("pluginParams"));
    let setup = serde_json::to_vec(&serde_json::json!({"node":d.id,"params":params}))
        .map_err(|_| Refusal::Program)?;
    if setup.len() > text_runner::LIMIT {
        return Err(Refusal::Program);
    }
    Ok(Route {
        kind: d.kind.clone(),
        virtual_mic: target == "core.output",
        setup,
    })
}

/// Explicit per-start decisions. The indicator must stay visible until the session ends.
pub(crate) struct Start {
    pub virtual_mic: bool,
    pub network: bool,
    pub gpu: bool,
    pub indicator: Arc<dyn Fn() -> bool + Send + Sync>,
}

pub(super) struct Running {
    pub(super) installation: String,
    child: text_runner::Child,
    session: std::sync::Weak<Session>,
    kind: String,
    token: Arc<()>,
}
impl Drop for Running {
    fn drop(&mut self) {
        text_runner::terminate(&mut self.child)
    }
}

type Job = Box<dyn FnOnce(&mut std::process::ChildStdin, &mut std::process::ChildStdout) + Send>;
pub(crate) struct Session {
    host: super::Host,
    virtual_mic: bool,
    started: std::time::Instant,
    namespace: String,
    recognition: std::sync::OnceLock<mpsc::SyncSender<(std::time::Instant, Vec<u8>)>>,
    busy: std::sync::Mutex<()>,
    missed: std::sync::atomic::AtomicBool,
    key: (u64, String),
    token: Arc<()>,
    jobs: mpsc::SyncSender<Job>,
    kind: String,
    indicator: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl Core {
    /// Always resolve the applied graph and recheck the installed copy at launch.
    pub(crate) fn start_media_plugin(&self, id: &str, start: Start) -> Result<Arc<Session>, Fault> {
        let generation = self.plugins.lock_state().generation;
        let project = self.active_project().ok_or(Fault::Stopped)?;
        if !project.graph.node_is_enabled_in_graph(id)
            || self
                .read_project(project.id)
                .is_none_or(|saved| !project.is_run_of(&saved))
        {
            return Err(Fault::Permission);
        }
        let entry = project.graph.programs.get(id).ok_or(Fault::Permission)?;
        let route = route(&project.graph, id, entry).map_err(|_| Fault::Permission)?;
        let m = &entry.manifest;
        if route.virtual_mic && !start.virtual_mic
            || m.has_capability(Capability::Network) != start.network
            || m.has_capability(Capability::Gpu) != start.gpu
            || !(start.indicator)()
        {
            return Err(Fault::Permission);
        }
        let _edit = self.plugins.registry.lock().unwrap();
        let root = self.plugin_root();
        let exe = entry.permitted(&root).map_err(|_| Fault::Permission)?;
        let key = (project.id, id.to_owned());
        let mut state = self.plugins.lock_state();
        if state.generation != generation
            || state.stopped
            || state.closing
            || state.retired.contains(&entry.installation)
        {
            return Err(Fault::Stopped);
        }
        if matches!(route.kind.as_str(), "audio.mic" | "audio.convert")
            && state
                .media
                .values()
                .any(|r| matches!(r.kind.as_str(), "audio.mic" | "audio.convert"))
        {
            return Err(Fault::Busy);
        }
        if state.media.contains_key(&key) || state.media.values().any(|v| v.kind == route.kind) {
            return Err(Fault::Busy);
        }
        let (child, mut tx, mut rx) =
            text_runner::spawn_program(exe, root, None, !start.network && !start.gpu)?;
        let token = Arc::new(());
        let running = Running {
            session: std::sync::Weak::new(),
            kind: route.kind.clone(),
            installation: entry.installation.clone(),
            child,
            token: token.clone(),
        };
        let (jobs, requests) = mpsc::sync_channel::<Job>(1);
        std::thread::Builder::new()
            .name("plugin-media".into())
            .spawn(move || {
                while let Ok(job) = requests.recv() {
                    job(&mut tx, &mut rx)
                }
            })
            .map_err(|_| Fault::Exit)?;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let session = Arc::new(Session {
            namespace: format!(
                "media-{}",
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ),
            virtual_mic: route.virtual_mic,
            started: std::time::Instant::now(),
            recognition: Default::default(),
            busy: Default::default(),
            missed: Default::default(),
            host: self.plugins.clone(),
            key,
            token,
            jobs,
            kind: route.kind,
            indicator: start.indicator,
        });
        state.media_armed.insert(session.kind.clone());
        state.media.insert(session.key.clone(), running);
        drop(state);
        drop(_edit);
        session.exchange(Duration::from_secs(2), move |tx, _| {
            packet(tx, &route.setup)
        })?;
        // Reserve the slot before setup, but keep producers out until setup is flushed.
        let mut state = self.plugins.lock_state();
        let running = state
            .media
            .get_mut(&session.key)
            .filter(|r| Arc::ptr_eq(&r.token, &session.token))
            .ok_or(Fault::Stopped)?;
        running.session = Arc::downgrade(&session);
        Ok(session)
    }
}

fn packet(mut tx: impl Write, data: &[u8]) -> io::Result<()> {
    if data.len() > text_runner::LIMIT {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    tx.write_all(&(data.len() as u32).to_le_bytes())?;
    tx.write_all(data)?;
    tx.flush()
}

fn pcm() -> PipeFormat {
    PipeFormat::new(Format::Pcm {
        hz: 48000,
        samples: 960,
    })
    .unwrap()
}

fn synthesis(mut rx: impl Read) -> io::Result<Vec<u8>> {
    let mut count = [0; 4];
    rx.read_exact(&mut count)?;
    let count = u32::from_le_bytes(count);
    if !(1..=1500).contains(&count) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut audio = Vec::with_capacity(count as usize * 1920);
    for _ in 0..count {
        audio.extend(pcm().read(&mut rx)?)
    }
    Ok(audio)
}

impl Session {
    pub fn stop(&self) {
        let mut state = self.host.lock_state();
        if state
            .media
            .get(&self.key)
            .is_some_and(|r| Arc::ptr_eq(&r.token, &self.token))
        {
            state.media.remove(&self.key);
        }
    }
    pub fn active(&self) -> bool {
        if !(self.indicator)() {
            self.stop();
            return false;
        }
        self.host
            .lock_state()
            .media
            .get(&self.key)
            .is_some_and(|r| Arc::ptr_eq(&r.token, &self.token))
    }
    fn exchange<T: Send + 'static>(
        &self,
        timeout: Duration,
        op: impl FnOnce(&mut std::process::ChildStdin, &mut std::process::ChildStdout) -> io::Result<T>
        + Send
        + 'static,
    ) -> Result<T, Fault> {
        if !self.active() {
            return Err(Fault::Stopped);
        }
        let _busy = self.busy.try_lock().map_err(|_| Fault::Busy)?;
        let (tx, rx) = mpsc::sync_channel(1);
        let result = self
            .jobs
            .try_send(Box::new(move |input, output| {
                let _ = tx.send(op(input, output));
            }))
            .map_err(|_| Fault::Exit)
            .and_then(|_| rx.recv_timeout(timeout).map_err(|_| Fault::Timeout))
            .and_then(|v| v.map_err(|_| Fault::Output));
        if !self.active() {
            return Err(Fault::Stopped);
        }
        if matches!(self.kind.as_str(), "audio.post" | "audio.mic")
            && matches!(result, Err(Fault::Timeout))
            && !self.missed.swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            return result;
        }
        self.missed
            .store(false, std::sync::atomic::Ordering::Relaxed);
        if result.is_err() {
            self.stop()
        }
        result
    }
    /// Accept only a final message from the bound local chat source.
    pub(crate) fn synthesize(&self, text: &str) -> Result<Vec<u8>, Fault> {
        if self.kind != "audio.tts" || text.trim().is_empty() || text.len() > text_runner::LIMIT {
            return Err(Fault::Permission);
        }
        let text = text.to_owned();
        self.exchange(Duration::from_secs(6), move |tx, rx| {
            packet(tx, text.as_bytes())?;
            synthesis(rx)
        })
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop()
    }
}

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub virtual_mic: bool,
    pub network: bool,
    pub gpu: bool,
    installation: String,
    plan: u64,
    revision: u64,
}

pub struct DisplaySession {
    session: Arc<Session>,
    heartbeat: Arc<std::sync::Mutex<std::time::Instant>>,
}
impl std::fmt::Debug for DisplaySession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DisplaySession")
    }
}
impl DisplaySession {
    pub fn visible(&self) -> bool {
        if !self.session.active() {
            return false;
        }
        *self.heartbeat.lock().unwrap() = std::time::Instant::now();
        true
    }
}
impl Drop for DisplaySession {
    fn drop(&mut self) {
        self.session.stop()
    }
}

impl Core {
    pub fn media_choices(&self) -> Vec<Choice> {
        let Some(p) = self.active_project() else {
            return vec![];
        };
        p.graph
            .programs
            .iter()
            .filter_map(|(id, e)| {
                if e.manifest.kind != "media" || !p.graph.node_is_enabled_in_graph(id) {
                    return None;
                }
                let r = route(&p.graph, id, e).ok()?;
                Some(Choice {
                    id: id.clone(),
                    name: e.manifest.id.clone(),
                    kind: r.kind,
                    virtual_mic: r.virtual_mic,
                    network: e.manifest.has_capability(Capability::Network),
                    gpu: e.manifest.has_capability(Capability::Gpu),
                    installation: e.installation.clone(),
                    plan: p.id,
                    revision: p.revision,
                })
            })
            .collect()
    }
    pub fn start_display_session(
        self: &Arc<Self>,
        choice: &Choice,
        region: &str,
    ) -> Result<DisplaySession, Fault> {
        let capture = if choice.kind == "screen.region" {
            Some(screen::Capture::open(region)?)
        } else {
            None
        };
        let _workflow = self.lock_workflow_op();
        if !self.media_choices().contains(choice)
            || if choice.kind == "screen.region" {
                false
            } else if matches!(
                choice.kind.as_str(),
                "audio.mic" | "audio.recognize" | "audio.convert"
            ) {
                self.voice()
                    .is_none_or(|v| v.muted() || !v.conversion_hears_microphone())
            } else {
                self.speaks_into_virtual_mic() != choice.virtual_mic
            }
        {
            return Err(Fault::Permission);
        }
        let heartbeat = Arc::new(std::sync::Mutex::new(std::time::Instant::now()));
        let check = heartbeat.clone();
        let session = self.start_media_plugin(
            &choice.id,
            Start {
                virtual_mic: choice.virtual_mic,
                network: choice.network,
                gpu: choice.gpu,
                indicator: Arc::new(move || {
                    check.lock().unwrap().elapsed() < Duration::from_secs(1)
                }),
            },
        )?;
        let weak = Arc::downgrade(&session);
        std::thread::Builder::new()
            .name("media-indicator".into())
            .spawn(move || {
                while weak.upgrade().is_some_and(|s| s.active()) {
                    std::thread::sleep(Duration::from_millis(200))
                }
            })
            .map_err(|_| Fault::Exit)?;
        if choice.kind == "audio.recognize" {
            session.recognize(self)?;
        }
        if let Some(capture) = capture {
            capture.run(self, &session)?;
        }
        Ok(DisplaySession { session, heartbeat })
    }
    pub(crate) fn stop_speech_plugins(&self) {
        self.plugins
            .lock_state()
            .media
            .retain(|_, r| !matches!(r.kind.as_str(), "audio.tts" | "audio.post"));
    }
    pub(crate) fn stop_audio_plugins(&self) {
        self.plugins
            .lock_state()
            .media
            .retain(|_, r| r.kind == "screen.region");
    }
    pub(crate) fn media_armed(&self, kind: &str) -> bool {
        self.plugins.lock_state().media_armed.contains(kind)
    }
    pub(crate) fn media_session(&self, kind: &str) -> Option<Arc<Session>> {
        self.plugins
            .lock_state()
            .media
            .values()
            .find(|r| r.kind == kind)?
            .session
            .upgrade()
    }
    pub(crate) fn synthesize_chat(
        self: &Arc<Self>,
        text: &str,
        generation: u64,
        original: bool,
    ) -> Option<Result<(), ()>> {
        let Some(session) = self.media_session("audio.tts") else {
            return self.media_armed("audio.tts").then_some(Err(()));
        };
        if !original
            || self.voice_generation() != Some(generation)
            || self.voice().is_none_or(|v| v.muted() || !v.speech_on())
            || self.speaks_into_virtual_mic() != session.virtual_mic
        {
            return Some(Err(()));
        }
        let core = Arc::downgrade(self);
        let text = text.to_owned();
        Some(
            std::thread::Builder::new()
                .name("plugin-synthesis".into())
                .spawn(move || {
                    let Ok(bytes) = session.synthesize(&text) else {
                        return;
                    };
                    let Ok(clip) = astarot_tts::Clip::new(bytes, 48000, 1) else {
                        session.stop();
                        return;
                    };
                    if let Some(core) = core.upgrade()
                        && core.speaks_into_virtual_mic() == session.virtual_mic
                        && let Some(voice) = core.voice()
                        && session.active()
                    {
                        let _ = voice.play_chat_clip(clip, astarot_tts::scheduler::ClipOrigin::PluginTts, generation);
                    }
                })
                .map(|_| ())
                .map_err(|_| ()),
        )
    }
}
