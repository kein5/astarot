//! Local recording is a separate, explicit grant for the active plan. Producers
//! never wait for a disk or a worker, including at stop.
mod destination;

use destination::create_part;
pub use destination::{Destination, PresetLocation, Recovery, export_parent, unfinished};

pub(super) fn export_json(path: &Path, destination: &Destination, bytes: &[u8]) -> io::Result<PresetLocation> {
    destination::export_to(path, destination, |file| file.write_all(bytes))
}

use super::{Core, Project};
use astarot_tts::events::AudioFrame;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const SOURCES: [&str; 4] = ["mic", "chat", "speaker", "ocr"];
pub const TXT: u8 = 1;
pub const SRT: u8 = 2;
pub const WAV: u8 = 4;
pub const TRANSLATED: u8 = 8;
const GOOD: u64 = u64::MAX;

#[derive(Default)]
pub(super) struct Recorder {
    state: Mutex<State>,
    enabled: std::sync::atomic::AtomicBool,
}
#[derive(Default)]
struct State {
    stops: usize,
    run: Option<Run>,
    sequence: u64,
    batches: Vec<Batch>,
    finished: Vec<u64>,
    warnings: Vec<Warnings>,
}
struct Batch {
    id: u64,
    results: Vec<(String, Arc<AtomicU64>)>,
    workers: Vec<(std::thread::JoinHandle<()>, Arc<Progress>)>,
}
impl Batch {
    fn pending(&self) -> bool {
        self.workers.iter().any(|(job, _)| !job.is_finished())
    }
}

// Keep only notification data after a worker exits. A later save must not
// discard a path or gap the user has not yet reviewed.
#[derive(Default)]
struct Warnings {
    id: u64,
    gaps: Vec<(String, u64)>,
    partial: Vec<String>,
    finalize_failed: Vec<String>,
    no_audio: Vec<String>,
    cleanup: Vec<String>,
    relocated: Vec<PathBuf>,
}

impl Warnings {
    fn read(batch: &Batch) -> Self {
        let mut warnings = Self { id: batch.id, ..Self::default() };
        for (name, at) in &batch.results {
            let at = at.load(Relaxed);
            if at != GOOD {
                warnings.gaps.push((name.clone(), at));
            }
        }
        for (_, progress) in &batch.workers {
            match &*progress.recording.lock().unwrap() {
                Some(InterruptedRecording::FinalizeFailed(name)) => warnings.finalize_failed.push(name.clone()),
                Some(InterruptedRecording::Playable(name)) => warnings.partial.push(name.clone()),
                Some(InterruptedRecording::NoAudio(name)) => warnings.no_audio.push(name.clone()),
                None => {}
            }
            warnings.cleanup.extend(progress.cleanup.lock().unwrap().iter().cloned());
            warnings.relocated.extend(progress.relocated.lock().unwrap().iter().cloned());
        }
        warnings
    }

    fn show(&self, status: &mut FileStatus) {
        status.no_audio.extend(self.no_audio.iter().cloned());
        status.finalize_failed.extend(self.finalize_failed.iter().cloned());
        status.partial.extend(self.partial.iter().cloned());
        status.gaps.extend(self.gaps.iter().cloned());
        status.cleanup.extend(self.cleanup.iter().cloned());
        status.relocated.extend(self.relocated.iter().map(|path| (self.id, path.clone())));
    }
}

impl State {
    fn collect_finished(&mut self) {
        self.batches.retain(|batch| {
            if batch.pending() {
                return true;
            }
            let result = Warnings::read(batch);
            let complete = result.gaps.is_empty() && result.finalize_failed.is_empty() && result.relocated.is_empty();
            if complete {
                self.finished.push(batch.id);
                if self.finished.len() > 3 {
                    self.finished.remove(0);
                }
            }
            if !complete || !result.cleanup.is_empty() {
                self.warnings.push(result);
            }
            false
        });
    }
}

#[derive(Default)]
pub struct FileStatus {
    pub stopping: bool,
    pub active: Option<u64>,
    pub finalizing: Vec<u64>,
    pub finished: Vec<u64>,
    pub warning_ids: Vec<u64>,
    pub gaps: Vec<(String, u64)>,
    pub partial: Vec<String>,
    pub finalize_failed: Vec<String>,
    pub no_audio: Vec<String>,
    pub cleanup: Vec<String>,
    pub relocated: Vec<(u64, PathBuf)>,
}

struct Run {
    start: Instant,
    speech_ns: i64,
    outputs: Vec<Output>,
}
struct Output {
    source: String,
    kind: u8,
    tx: SyncSender<Packet>,
    progress: Arc<Progress>,
}
enum InterruptedRecording {
    Playable(String),
    FinalizeFailed(String),
    NoAudio(String),
}

struct Progress {
    cleanup: Mutex<Vec<String>>,
    relocated: Mutex<Vec<PathBuf>>,
    missing: Arc<AtomicU64>,
    interrupted: AtomicU64,
    recording: Mutex<Option<InterruptedRecording>>,
    audio_us: AtomicU64,
}
struct Packet {
    at: u64,
    end: u64,
    data: Data,
}
enum Data {
    Text(String, Option<Arc<crate::plugin::StageCache>>, Duration),
    Audio(AudioFrame, u64),
}

impl Progress {
    fn new() -> Self {
        Self {
            cleanup: Mutex::default(),
            relocated: Mutex::default(),
            missing: Arc::new(AtomicU64::new(GOOD)),
            interrupted: AtomicU64::new(GOOD),
            recording: Mutex::default(),
            audio_us: AtomicU64::new(0),
        }
    }

    fn fail(&self, at: u64) {
        self.missing.fetch_min(at, Relaxed);
    }
    fn live(&self) -> bool {
        self.missing.load(Relaxed) == GOOD
    }
}
impl Output {
    fn send(&self, packet: Packet) {
        let at = packet.at;
        if self.progress.live() && self.tx.try_send(packet).is_err() {
            self.progress.fail(at);
        }
    }
}

/// One owner per screen awaiting stop acknowledgements. Dropping the screen
/// or timing out releases its hold without releasing another screen's hold.
pub struct FileStartHold(Arc<Core>);

impl Drop for FileStartHold {
    fn drop(&mut self) {
        self.0.delivery.files.state.lock().unwrap().stops -= 1;
    }
}

impl Project {
    // Keep the four legacy settings slots unchanged. Use a graph index in filenames so an
    // imported node ID can never be interpreted as part of a path.
    /// Each recording input, its filename label and its text format flags, for the save dialog
    /// and the workers it starts.
    pub fn plugin_recordings(&self) -> impl Iterator<Item = (&super::free_graph::GraphNode, String, u8)> {
        self.graph.nodes.iter().enumerate().filter_map(|(index, node)| {
            let route = self.graph.plugin_route(&node.id)?.ok()?;
            if !route.is_input() { return None; }
            let mut bits = 0;
            for dest in route.enabled_destinations(&self.graph) {
                bits |= match dest.sink.as_str() {
                    "core.file.txt" => TXT,
                    "core.file.srt" => SRT,
                    "core.file.translated_srt" if dest.via_translate => TRANSLATED,
                    _ => 0,
                };
            }
            (bits != 0).then(|| (node, format!("plugin-{index}"), bits))
        })
    }
}

impl Core {
    #[must_use]
    pub fn hold_file_starts(self: &Arc<Self>) -> FileStartHold {
        self.delivery.files.state.lock().unwrap().stops += 1;
        FileStartHold(self.clone())
    }

    pub fn saving_files(&self) -> bool {
        self.delivery
            .files
            .state
            .lock()
            .unwrap()
            .run
            .as_ref()
            .is_some_and(|r| r.outputs.iter().any(|o| o.progress.live()))
    }
    pub fn file_status(&self) -> FileStatus {
        let mut state = self.delivery.files.state.lock().unwrap();
        state.collect_finished();
        let mut status = FileStatus { stopping: state.stops != 0, finished: state.finished.clone(), ..Default::default() };
        if state.run.as_ref().is_some_and(|r| r.outputs.iter().any(|o| o.progress.live())) {
            status.active = Some(state.sequence);
        }
        for warning in &state.warnings {
            warning.show(&mut status);
            status.warning_ids.push(warning.id);
        }
        for batch in &state.batches {
            Warnings::read(batch).show(&mut status);
            if status.active != Some(batch.id) {
                status.finalizing.push(batch.id);
            }
        }
        status
    }

    /// A delayed click must not clear errors that arrived after the displayed snapshot.
    pub fn acknowledge_file_warnings(&self, displayed: &[u64]) {
        let ids: std::collections::HashSet<_> = displayed.iter().copied().collect();
        self.delivery.files.state.lock().unwrap().warnings.retain(|warning| !ids.contains(&warning.id));
    }

    pub fn incomplete_files(&self) -> Vec<(String, u64)> {
        self.file_status().gaps
    }

    pub fn stop_files(&self) {
        let mut state = self.delivery.files.state.lock().unwrap();
        self.delivery.files.enabled.store(false, Relaxed);
        state.run = None;
    }

    /// Shutdown may wait briefly after closing admission. Neither the audio
    /// worker nor Stop all waits here.
    pub(crate) fn finish_files(&self) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            {
                let state = self.delivery.files.state.lock().unwrap();
                if !state.batches.iter().any(Batch::pending) {
                    return;
                }
                if Instant::now() >= deadline {
                    for (job, progress) in state.batches.iter().flat_map(|batch| &batch.workers) {
                        if !job.is_finished() {
                            progress.fail(0);
                        }
                    }
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn start_files(&self, project: &Project, folder: &Path, epoch: u64) -> io::Result<()> {
        self.start_files_at(project, folder, epoch, &Destination::prepare(folder)?)
    }

    pub fn start_files_at(&self, project: &Project, folder: &Path, epoch: u64, destination: &Destination) -> io::Result<()> {
        if !folder.is_absolute() || !project.has_files() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let folder = Arc::new(destination.confirm(folder)?);
        let selected = self.delivery.selected.read().unwrap();
        let mut state = self.delivery.files.state.lock().unwrap();
        if state.stops != 0
            || selected.as_ref() != Some(project)
            || !self.delivery.current(epoch)
            || self.shutdown_requested()
            || state.run.as_ref().is_some_and(|r| r.outputs.iter().any(|o| o.progress.live()))
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let mut run = Run { start: Instant::now(), speech_ns: astarot_tts::clock::monotonic_ns(), outputs: vec![] };
        state.collect_finished();
        if state.batches.iter().flat_map(|b| &b.workers).filter(|(job, _)| !job.is_finished()).count() > 32 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        state.sequence += 1;
        let sequence = state.sequence;
        let mut batch = Batch { id: sequence, workers: Vec::new(), results: Vec::new() };
        let builtins = SOURCES.into_iter().zip(project.files)
            .map(|(source, bits)| (source.to_owned(), source.to_owned(), bits));
        let plugins = project.plugin_recordings()
            .map(|(node, label, bits)| (format!("plugin_input:{}", node.id), label, bits));
        for (source, label, bits) in builtins.chain(plugins) {
            for (kind, ext) in [(TXT, "txt"), (SRT, "srt"), (WAV, "wav"), (TRANSLATED, "translated.srt")] {
                if bits & kind == 0 {
                    continue;
                }
                let name = format!("astarot-{id}-{label}.{ext}");
                let path = PathBuf::from(&name);
                let folder = folder.clone();
                let (tx, rx) = sync_channel(256);
                let progress = Arc::new(Progress::new());
                batch.results.push((name, progress.missing.clone()));
                let worker = progress.clone();
                let branch = match kind {
                    SRT => self.plugin_branch(project, &source, "core.file.srt"),
                    TXT => self.plugin_branch(project, &source, "core.file.txt"),
                    TRANSLATED => self.plugin_branch(project, &source, "core.file.translated_srt"),
                    _ => None,
                };
                match std::thread::Builder::new().name("plan-file".into()).spawn(move || {
                    let mut at = 0;
                    if !matches!(
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| write_stream(
                            &folder,
                            path,
                            kind,
                            rx,
                            &worker,
                            &mut at,
                            create_part,
                            branch,
                        ))),
                        Ok(Ok(()))
                    ) {
                        worker.fail(at)
                    }
                }) {
                    Ok(job) => batch.workers.push((job, progress.clone())),
                    Err(_) => progress.fail(0),
                }
                run.outputs.push(Output { source: source.clone(), kind, tx, progress });
            }
        }
        state.batches.push(batch);
        state.run = Some(run);
        self.delivery.files.enabled.store(true, Relaxed);
        Ok(())
    }

    pub(crate) fn file_audio(&self, source: &str, stamp: i64, file_run: Option<u64>, frame: Option<&AudioFrame>) {
        if !self.delivery.files.enabled.load(Relaxed) {
            return;
        }
        if source == "mic" && self.mic_held_back() {
            return;
        }
        let mut state = self.delivery.files.state.lock().unwrap();
        // Chat speech may be queued after a stop and restart. Only its original
        // admission can authorize file output, even for a WAV-only route.
        if source == "chat" && file_run != Some(state.sequence) {
            return;
        }
        let Some(run) = &mut state.run else { return };
        if stamp < run.speech_ns {
            return;
        }
        for out in run.outputs.iter().filter(|o| o.source == source && o.kind == WAV && o.progress.live()) {
            let at = run.start.elapsed().as_millis() as u64;
            let Some(frame) = frame else {
                // The producer stopped. Disconnect it, but let the writer drain
                // queued PCM and publish just as it does on an explicit stop.
                out.progress.interrupted.store(at, Relaxed);
                continue;
            };
            let us = (frame.pcm().len() as u64 * 500_000)
                .div_ceil(u64::from(frame.sample_rate()) * u64::from(frame.channels()));
            if out.progress.audio_us.fetch_add(us, Relaxed) + us > 2_000_000 {
                out.progress.fail(at);
                continue;
            }
            out.send(Packet { at, end: at, data: Data::Audio(frame.clone(), us) });
        }
        run.outputs.retain(|out| out.progress.live() && out.progress.interrupted.load(Relaxed) == GOOD);
    }

    pub(crate) fn file_text(
        &self,
        source: &str,
        admitted: Instant,
        span: Option<(Instant, Instant)>,
        text: Option<&str>,
        translated: bool,
    ) -> Option<u64> {
        self.file_text_with_cache(
            source,
            admitted,
            span,
            text,
            translated,
            None,
            crate::plugin::MAX_CHAIN_TIMEOUT,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn file_text_with_cache(
        &self,
        source: &str,
        admitted: Instant,
        span: Option<(Instant, Instant)>,
        text: Option<&str>,
        translated: bool,
        cache: Option<&Arc<crate::plugin::StageCache>>,
        budget: Duration,
    ) -> Option<u64> {
        #[cfg(test)]
        self.received_by(if translated { "file_translation" } else { "file_original" });
        if !self.delivery.files.enabled.load(Relaxed) {
            return None;
        }
        let mut state = self.delivery.files.state.lock().unwrap();
        let run = state.run.as_mut()?;
        if admitted < run.start || span.is_some_and(|(start, _)| start < run.start) {
            return None;
        }
        let (start, end) = span.unwrap_or((admitted, admitted + Duration::from_secs(2)));
        let at = start.saturating_duration_since(run.start).as_millis() as u64;
        let end = end.saturating_duration_since(run.start).as_millis() as u64;
        for out in run.outputs.iter().filter(|o| {
            o.source == source && o.kind != WAV && (o.kind == TRANSLATED) == translated && o.progress.live()
        }) {
            if out.kind != TXT && span.is_none() && matches!(source, "mic" | "speaker") {
                out.progress.fail(at);
                continue;
            }
            if let Some(text) = text.filter(|s| !s.trim().is_empty() && s.len() <= 65536) {
                #[cfg(test)]
                self.received_by(match out.kind { TXT => "txt", SRT => "srt", TRANSLATED => "translated_srt", _ => unreachable!() });
                out.send(Packet {
                    at,
                    end: end.max(at + 1),
                    data: Data::Text(text.replace(['\r', '\n'], " "), cache.cloned(), budget),
                });
            } else {
                out.progress.fail(at)
            }
        }
        run.outputs.retain(|out| out.progress.live());
        Some(state.sequence)
    }
}

fn time(ms: u64) -> String {
    format!("{:02}:{:02}:{:02},{:03}", ms / 3600000, ms / 60000 % 60, ms / 1000 % 60, ms % 1000)
}

// Keep text on disk. A device handover may let a later translation finish first.
// Only rebuild an out-of-order SRT, leaving the original part recoverable on failure.
fn reorder(file: &mut File, path: &Path, cues: &mut [(u64, u64, u64)], at: &mut u64) -> io::Result<File> {
    cues.sort_by_key(|cue| cue.0);
    *at = cues[0].0;
    let mut sorted = create_part(path)?;
    for (i, &(start, offset, length)) in cues.iter().enumerate() {
        *at = start;
        writeln!(sorted, "{}", i + 1)?;
        file.seek(SeekFrom::Start(offset))?;
        if io::copy(&mut Read::by_ref(file).take(length), &mut sorted)? != length {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
    sorted.sync_all()?;
    Ok(sorted)
}

// After the link succeeds the final file is complete. A leftover temporary
// name needs attention but must not stop the next WAV segment or mark a gap.
fn publish(
    folder: &destination::Folder,
    target: &Path,
    part: (&Path, File),
    sorted: Option<(&Path, File)>,
    progress: &Progress,
    branch: Option<&crate::plugin::Branch>,
    remove: fn(&File, &Path) -> io::Result<()>,
) -> io::Result<()> {
    let (source, file) = sorted.as_ref().unwrap_or(&part);
    destination::link(file, source, target, || {
        if let Some(branch) = branch { branch.check_publication()?; }
        Ok(())
    })?;
    if let Some(location) = folder.check_location(file, target) {
        progress.relocated.lock().unwrap().push(location);
    }
    for (path, file) in sorted.into_iter().chain([part]) {
        if let Err(error) = remove(&file, path)
            && error.kind() != io::ErrorKind::NotFound
        {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let mut leftovers = progress.cleanup.lock().unwrap();
            if leftovers.len() < 64 {
                leftovers.push(name);
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_stream(
    folder: &destination::Folder,
    path: PathBuf,
    kind: u8,
    rx: Receiver<Packet>,
    progress: &Progress,
    at: &mut u64,
    open: fn(&Path) -> io::Result<File>,
    branch: Option<crate::plugin::Branch>,
) -> io::Result<()> {
    let mut segment = 0;
    let mut packets = rx.into_iter().peekable();
    while packets.peek().is_some() {
        *at = packets.peek().unwrap().at;
        let directory = folder.open()?;
        let path = folder.path(&directory).join(&path);
        let target = if segment == 0 { path.clone() } else { path.with_extension(format!("{segment}.wav")) };
        let parts = folder.parts(&directory)?;
        let temporary = folder.path(&parts).join(target.file_name().unwrap());
        let part = temporary.with_added_extension("part");
        let mut file = open(&part)?;
        let mut size = 0u32;
        let mut format = None;
        let mut count = 0u64;
        let mut cues = Vec::new();
        let mut unordered = false;
        let mut offset = 0;
        while let Some(packet) = packets.peek() {
            if !progress.live() {
                progress.fail(packet.at);
                return Ok(());
            }
            if kind == WAV && count > 0 && packet.at < *at {
                progress.fail(packet.at);
                return Ok(());
            }
            *at = packet.at;
            count += 1;
            match &packet.data {
                Data::Text(text, cache, budget) => {
                    let transformed;
                    let _recording;
                    let text = if let Some(branch) = &branch {
                        transformed = branch
                            .run_with_cache_and_budget(text, *budget, cache.as_ref())
                            .map_err(|_| io::ErrorKind::InvalidData)?
                            .replace(['\r', '\n'], " ");
                        #[cfg(test)]
                        if let Some(hook) = &branch.before_file_write { hook(); }
                        if !branch.accepts_output(&transformed) {
                            return Err(io::ErrorKind::PermissionDenied.into());
                        }
                        _recording = branch.recording_guard().ok_or(io::ErrorKind::PermissionDenied)?;
                        #[cfg(test)]
                        if let Some(hook) = &branch.after_file_guard { hook(); }
                        &transformed
                    } else {
                        text
                    };
                    let before = offset;
                    if kind == TXT {
                        writeln!(file, "{text}")?;
                        offset += text.len() as u64 + 1;
                    } else {
                        let number = format!("{count}\n");
                        let body = format!("{} --> {}\n{text}\n\n", time(packet.at), time(packet.end));
                        write!(file, "{number}{body}")?;
                        unordered |= cues.last().is_some_and(|&(start, _, _)| packet.at < start);
                        offset += number.len() as u64;
                        cues.push((packet.at, offset, body.len() as u64));
                        offset += body.len() as u64;
                    }
                    // Only commit the provisional cue if the run is still live.
                    // Stop never waits for disk I/O. If it won, discard the cue
                    // even from the unfinished file and never publish the part.
                    if let Some(branch) = &branch && branch.delivery_guard().is_none() {
                        file.set_len(before)?;
                        return Err(io::ErrorKind::Interrupted.into());
                    }
                }
                Data::Audio(frame, us) => {
                    let fmt = (frame.sample_rate(), frame.channels());
                    let len = frame.pcm().len() as u32;
                    if format.is_some_and(|f| f != fmt) || size > u32::MAX - 36 - len {
                        break;
                    }
                    if format.is_none() {
                        file.write_all(&astarot_transcription::pcm::wav(&[], fmt.0, fmt.1))?;
                        format = Some(fmt)
                    }
                    file.write_all(frame.pcm())?;
                    size += len;
                    progress.audio_us.fetch_sub(*us, Relaxed);
                }
            }
            packets.next();
        }
        if !progress.live() {
            return Ok(());
        }
        if let Some((rate, channels)) = format {
            let mut header = astarot_transcription::pcm::wav(&[], rate, channels);
            header[4..8].copy_from_slice(&(36 + size).to_le_bytes());
            header[40..44].copy_from_slice(&size.to_le_bytes());
            file.rewind()?;
            file.write_all(&header)?;
        }
        file.sync_all()?;
        let sorted = temporary.with_added_extension("sorted.part");
        let ordered = if unordered { Some((sorted.as_path(), reorder(&mut file, &sorted, &mut cues, at)?)) } else { None };
        // Publish without replacing another recording, also on Windows.
        if !progress.live() {
            return Ok(());
        }
        let result = folder.open().and_then(|_confirmed| {
            #[cfg(test)]
            if let Some(hook) = branch.as_ref().and_then(|b| b.before_publish.as_ref()) { hook(); }
            let _permission = branch.as_ref().map(|b| b.publication_guard()).transpose()?;
            publish(folder, &target, (&part, file), ordered, progress, branch.as_ref(), destination::cleanup)
        });
        // Only the last segment has drained the channel. Earlier failures
        // leave queued audio unwritten and still need the gap warning.
        if result.is_err() && kind == WAV && packets.peek().is_none() {
            let name = part.file_name().unwrap().to_string_lossy().into_owned();
            *progress.recording.lock().unwrap() = Some(InterruptedRecording::FinalizeFailed(name));
            let interrupted = progress.interrupted.load(Relaxed);
            if interrupted != GOOD {
                progress.fail(interrupted);
            }
            return Ok(());
        }
        result?;
        segment += 1;
    }
    let interrupted = progress.interrupted.load(Relaxed);
    if interrupted != GOOD {
        let name = path.to_string_lossy().into_owned();
        *progress.recording.lock().unwrap() = Some(if segment > 0 {
            InterruptedRecording::Playable(name)
        } else {
            InterruptedRecording::NoAudio(name)
        });
        progress.fail(interrupted);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::{Services, test_support::core};
    use std::{fs, time::Duration};

    fn wait_for(folder: &Path, suffix: &str) -> Vec<u8> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(path) = fs::read_dir(folder)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .find(|p| p.to_string_lossy().ends_with(suffix))
            {
                return fs::read(path).unwrap();
            }
            assert!(Instant::now() < deadline, "missing {suffix}");
            std::thread::yield_now();
        }
    }

    #[test]
    fn explicit_consent_separates_inputs_and_preserves_audio_and_utterance_times() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut p = core.default_project().duplicate("copy".into());
        p.files = [0, TXT | WAV | SRT, SRT | TRANSLATED, 0];
        let p = core.save_project(p).unwrap();
        assert!(core.start_files(&p, dir.path(), core.delivery_epoch()).is_err());
        assert!(core.select_project(p.clone(), core.delivery_epoch()));
        let epoch = core.delivery_epoch();
        assert!(!core.saving_files());
        let stale = Instant::now();
        core.start_files(&p, dir.path(), epoch).unwrap();
        let start = core.delivery.files.state.lock().unwrap().run.as_ref().unwrap().start;
        let at = |ms| start + Duration::from_millis(ms);
        core.file_text("chat", stale, None, Some("old"), false);
        core.file_text("mic", at(1), None, Some("private"), false);
        let authorized = core.file_text("chat", at(14), None, Some("one\nline"), false);
        core.file_text("chat", at(500), None, Some("two"), false);
        let interval = Some((at(123), at(2345)));
        core.file_text("speaker", at(4000), interval, Some("original"), false);
        core.file_text("speaker", at(4500), Some((at(3000), at(4000))), Some("later"), true);
        core.file_text("speaker", at(5000), interval, Some("translated"), true);
        let audio = AudioFrame::mono(vec![42; 16000], 8000).unwrap();
        core.file_audio("chat", 0, authorized, Some(&audio));
        core.file_audio("chat", i64::MAX, authorized, Some(&audio));
        core.revoke_delivery();
        assert!(!core.saving_files());
        assert!(core.start_files(&p, dir.path(), epoch).is_err());
        core.file_text("chat", at(6000), None, Some("late"), false);
        assert_eq!(wait_for(dir.path(), "chat.txt"), b"one line\ntwo\n");
        assert!(wait_for(dir.path(), "chat.srt").starts_with(b"1\n00:00:00,014 --> 00:00:02,014\n"));
        for suffix in ["speaker.srt", "speaker.translated.srt"] {
            assert!(wait_for(dir.path(), suffix).starts_with(b"1\n00:00:00,123 --> 00:00:02,345\n"));
        }
        assert_eq!(
            wait_for(dir.path(), "speaker.translated.srt"),
            b"1\n00:00:00,123 --> 00:00:02,345\ntranslated\n\n2\n00:00:03,000 --> 00:00:04,000\nlater\n\n"
        );
        let wav = wait_for(dir.path(), "chat.wav");
        assert_eq!(&wav[44..], audio.pcm());
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 16000);
        assert!(core.incomplete_files().is_empty());
    }

    #[test]
    fn reorder_failure_reports_the_cue_being_copied_and_keeps_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("captions.srt.part");
        fs::write(&original, b"original").unwrap();
        let mut input = File::open(&original).unwrap();
        let mut at = 5000;
        let mut cues = [(3000, 0, 1), (1000, 10, 1), (5000, 1, 1)];
        let err = reorder(&mut input, &dir.path().join("sorted.part"), &mut cues, &mut at).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(at, 1000);
        assert_eq!(fs::read(original).unwrap(), b"original");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_move_between_confirmation_and_link_reports_the_actual_file_instead_of_normal_completion() {
        let root = tempfile::tempdir().unwrap();
        let core = core(root.path(), Services::default());
        let selected = root.path().join("selected");
        let moved = root.path().join("moved");
        fs::create_dir(&selected).unwrap();
        let folder = destination::Folder::select(&selected).unwrap();
        let directory = folder.open().unwrap();
        let parts = folder.parts(&directory).unwrap();
        let target = folder.path(&directory).join("captions.srt");
        let part = folder.path(&parts).join("captions.srt.part");
        let mut file = create_part(&part).unwrap();
        file.write_all(b"captions").unwrap();
        file.sync_all().unwrap();
        let progress = Arc::new(Progress::new());
        let _confirmed = folder.open().unwrap();
        fs::rename(&selected, &moved).unwrap();
        fs::create_dir(&selected).unwrap();
        publish(&folder, &target, (&part, file), None, &progress, None, destination::cleanup).unwrap();
        // One WAV worker may publish more than one segment through the same handle.
        let next = folder.path(&directory).join("next.wav");
        let temp = folder.path(&parts).join("next.wav.part");
        let file = create_part(&temp).unwrap();
        file.sync_all().unwrap();
        publish(&folder, &next, (&temp, file), None, &progress, None, destination::cleanup).unwrap();
        let actual = moved.join("captions.srt");
        assert_eq!(fs::read(&actual).unwrap(), b"captions");
        assert!(!selected.join("captions.srt").exists());
        assert!(progress.live());
        let worker = std::thread::spawn(|| {});
        core.delivery.files.state.lock().unwrap().batches.push(Batch {
            id: 1,
            results: Vec::new(),
            workers: vec![(worker, progress)],
        });
        core.finish_files();
        let status = core.file_status();
        assert!(status.finished.is_empty());
        assert!(status.gaps.is_empty());
        assert_eq!(status.relocated, [(1, actual), (1, moved.join("next.wav"))]);
        assert_eq!(core.file_status().relocated, status.relocated);
        core.acknowledge_file_warnings(&status.warning_ids);
        assert!(core.file_status().relocated.is_empty());
    }

    #[test]
    fn cleanup_failure_after_link_keeps_the_output_complete() {
        for reordered in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("captions.srt");
            let part = target.with_added_extension("part");
            let sorted = target.with_added_extension("sorted.part");
            fs::write(&part, b"original").unwrap();
            fs::write(&sorted, b"sorted").unwrap();
            let progress = Progress::new();
            let source = if reordered { &sorted } else { &part };
            let ordered = reordered.then(|| (sorted.as_path(), File::open(&sorted).unwrap()));
            let folder = destination::Folder::select(dir.path()).unwrap();
            publish(&folder, &target, (&part, File::open(&part).unwrap()), ordered, &progress, None, |_, _| {
                Err(io::ErrorKind::PermissionDenied.into())
            })
            .unwrap();
            assert_eq!(fs::read(target).unwrap(), fs::read(source).unwrap());
            assert!(progress.live());
            assert_eq!(progress.cleanup.lock().unwrap().len(), if reordered { 2 } else { 1 });
        }
    }

    #[test]
    fn plugin_disconnect_before_file_write_withholds_the_cue() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let entry = super::super::plugin_tests::example(&c);
        let (p, id, out) = super::super::plugin_tests::turned_on(&c, &entry);
        let mut branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
        branch.before_file_write = Some(Box::new(move || {
            let mut draft = p.clone();
            draft.graph.disconnect_edge(&id, "text", &out, "text").unwrap();
            draft.sync_runtime_from_graph();
            c.save_project(draft).unwrap();
        }));
        let (tx, rx) = sync_channel(1);
        tx.send(Packet { at: 1234, end: 2345, data: Data::Text("pending".into(), None, crate::plugin::MAX_CHAIN_TIMEOUT) }).unwrap();
        drop(tx);
        let folder = destination::Folder::select(dir.path()).unwrap();
        let mut at = 0;
        let result = write_stream(&folder, "chat.srt".into(), SRT, rx, &Progress::new(), &mut at, create_part, Some(branch));
        assert!(!dir.path().join("chat.srt").exists());
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(at, 1234);
    }

    fn plugin_recording_case(action: &str) {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let entry = super::super::plugin_tests::example(&c);
        let (p, _, _) = super::super::plugin_tests::turned_on(&c, &entry);
        assert!(c.select_project(p.clone(), c.delivery_epoch()));
        let mut branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
        match action {
            "remove" => branch.before_file_write = Some(Box::new(move || c.remove_plugin(&entry).unwrap())),
            "replace" => branch.before_file_write = Some(Box::new(move || { c.install_plugin(&crate::plugin::Candidate::example(), Some(&entry)).unwrap(); })),
            "filter" => c.config().set("MIC_WORD_FILTER", serde_json::json!(["ASTAROT"])).map(drop).unwrap(),
            "stop" => branch.after_file_guard = Some(Box::new(move || { c.revoke_delivery(); })),
            _ => unreachable!(),
        }
        let (tx, rx) = sync_channel(1);
        tx.send(Packet { at: 1234, end: 2345, data: Data::Text("pending".into(), None, crate::plugin::MAX_CHAIN_TIMEOUT) }).unwrap();
        drop(tx);
        let folder = destination::Folder::select(dir.path()).unwrap();
        let mut at = 0;
        let progress = Progress::new();
        let result = write_stream(&folder, "astarot-chat.srt".into(), SRT, rx, &progress, &mut at, create_part, Some(branch));
        let path = dir.path().join("astarot-chat.srt");
        assert!(!path.exists(), "{action}");
        assert!(result.is_err());
        let recovery = unfinished(dir.path()).unwrap();
        assert_eq!(recovery.names.len(), 1);
        assert!(fs::read(dir.path().join(&recovery.names[0])).unwrap().is_empty());
        assert_eq!(at, 1234);
    }

    #[test]
    fn plugin_remove_rejects_pending_cue() { plugin_recording_case("remove"); }
    #[test]
    fn plugin_replacement_rejects_pending_cue() { plugin_recording_case("replace"); }
    #[test]
    fn plugin_file_checks_current_filter_after_conversion() { plugin_recording_case("filter"); }
    #[test]
    fn plugin_stop_after_guard_discards_uncommitted_cue() { plugin_recording_case("stop"); }

    #[derive(Clone, Copy, PartialEq)]
    enum StopAt { BeforeGuard, BeforeCommit, AfterCommit }

    fn stop_during_publication(when: StopAt, switch: bool) {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let entry = super::super::plugin_tests::example(&c);
        let (p, _, _) = super::super::plugin_tests::turned_on(&c, &entry);
        assert!(c.select_project(p.clone(), c.delivery_epoch()));
        let mut branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
        let (done, stopped) = sync_channel(1);
        let path = dir.path().join("astarot-chat.srt");
        let target = path.clone();
        let stop = move || {
            assert!(!target.exists());
            let epoch = c.revoke_delivery();
            if switch {
                assert!(c.select_project(c.default_project(), epoch));
            }
            assert!(!target.exists());
            done.send(()).unwrap();
        };
        match when {
            StopAt::BeforeGuard => branch.before_publish = Some(Box::new(stop)),
            StopAt::BeforeCommit => destination::BEFORE_COMMIT.set(Some(Box::new(stop))),
            StopAt::AfterCommit => destination::AFTER_COMMIT.set(Some(Box::new(stop))),
        }
        let (tx, rx) = sync_channel(1);
        tx.send(Packet { at: 100, end: 500, data: Data::Text("committed".into(), None, crate::plugin::MAX_CHAIN_TIMEOUT) }).unwrap();
        drop(tx);
        let folder = destination::Folder::select(dir.path()).unwrap();
        let mut at = 0;
        let result = write_stream(&folder, "astarot-chat.srt".into(), SRT, rx, &Progress::new(), &mut at, create_part, Some(branch));
        stopped.try_recv().expect("stop returned while publication was paused");
        if when == StopAt::AfterCommit {
            result.unwrap();
            assert!(fs::read_to_string(path).unwrap().contains("[ASTAROT] committed"));
            assert!(unfinished(dir.path()).unwrap().names.is_empty());
            return;
        }
        assert!(!path.exists(), "published after stop: {:?}", fs::read_to_string(&path));
        assert!(result.is_err());
        let recovery = unfinished(dir.path()).unwrap();
        assert_eq!(recovery.names.len(), 1);
        assert!(fs::read_to_string(dir.path().join(&recovery.names[0])).unwrap().contains("[ASTAROT] committed"));
    }

    #[test]
    fn plugin_stop_before_publication_guard() { stop_during_publication(StopAt::BeforeGuard, false); }
    #[test]
    fn plugin_switch_before_publication_guard() { stop_during_publication(StopAt::BeforeGuard, true); }
    #[test]
    fn plugin_stop_after_publication_guard() { stop_during_publication(StopAt::BeforeCommit, false); }
    #[test]
    fn plugin_switch_after_publication_guard() { stop_during_publication(StopAt::BeforeCommit, true); }

    #[test]
    fn plugin_stop_after_commit_returns_before_link() { stop_during_publication(StopAt::AfterCommit, false); }

    #[test]
    fn plugin_retirement_after_sync_prevents_publication() {
        for action in ["remove", "replace", "disconnect"] {
            let dir = tempfile::tempdir().unwrap();
            let c = core(dir.path(), Services::default());
            let entry = super::super::plugin_tests::example(&c);
            let (p, id, out) = super::super::plugin_tests::turned_on(&c, &entry);
            let mut branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
            branch.before_publish = Some(Box::new(move || match action {
                "remove" => c.remove_plugin(&entry).unwrap(),
                "replace" => { c.install_plugin(&crate::plugin::Candidate::example(), Some(&entry)).unwrap(); }
                _ => {
                    let mut draft = p.clone();
                    draft.graph.disconnect_edge(&id, "text", &out, "text").unwrap();
                    draft.sync_runtime_from_graph();
                    c.save_project(draft).unwrap();
                }
            }));
            let (tx, rx) = sync_channel(2);
            for at in [200, 100] {
                tx.send(Packet { at, end: at + 50, data: Data::Text("pending".into(), None, crate::plugin::MAX_CHAIN_TIMEOUT) }).unwrap();
            }
            drop(tx);
            let folder = destination::Folder::select(dir.path()).unwrap();
            let mut at = 0;
            let result = write_stream(&folder, "astarot-chat.srt".into(), SRT, rx, &Progress::new(), &mut at, create_part, Some(branch));
            assert!(!dir.path().join("astarot-chat.srt").exists(), "{action}");
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            assert!(!unfinished(dir.path()).unwrap().names.is_empty());
        }
    }

    #[test]
    fn plugin_switch_never_delivers_a_pending_cue_to_the_new_workflow() {
        let dir = tempfile::tempdir().unwrap();
        let c = core(dir.path(), Services::default());
        let entry = super::super::plugin_tests::example(&c);
        let (p, _, _) = super::super::plugin_tests::turned_on(&c, &entry);
        assert!(c.select_project(p.clone(), c.delivery_epoch()));
        let mut branch = c.plugin_branch(&p, "chat", "core.file.srt").unwrap();
        let calls = std::sync::atomic::AtomicUsize::new(0);
        branch.after_exchange = Some(Box::new(move || {
            if calls.fetch_add(1, Relaxed) == 1 {
                assert!(c.select_project(c.default_project(), c.revoke_delivery()));
            }
        }));
        let (tx, rx) = sync_channel(2);
        tx.send(Packet { at: 100, end: 500, data: Data::Text("first".into(), None, crate::plugin::MAX_CHAIN_TIMEOUT) }).unwrap();
        tx.send(Packet { at: 1234, end: 2345, data: Data::Text("pending".into(), None, crate::plugin::MAX_CHAIN_TIMEOUT) }).unwrap();
        drop(tx);
        let folder = destination::Folder::select(dir.path()).unwrap();
        let mut at = 0;
        let result = write_stream(&folder, "astarot-chat.srt".into(), SRT, rx, &Progress::new(), &mut at, create_part, Some(branch));
        assert!(result.is_err());
        assert_eq!(at, 1234);
        let recovery = unfinished(dir.path()).unwrap();
        assert_eq!(recovery.names.len(), 1);
        let saved = fs::read_to_string(dir.path().join(&recovery.names[0])).unwrap();
        assert!(saved.contains("[ASTAROT] first"));
        assert!(!saved.contains("pending"));
    }

    #[test]
    fn disk_full_reports_the_first_missing_time_and_never_publishes_a_complete_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("speech.txt");
        let progress = Progress::new();
        let (tx, rx) = sync_channel(1);
        tx.send(Packet { at: 1234, end: 2345, data: Data::Text("a".into(), None, crate::plugin::MAX_CHAIN_TIMEOUT) }).unwrap();
        drop(tx);
        let mut at = 0;
        #[cfg(target_os = "linux")]
        let full = |_: &Path| File::options().write(true).open("/dev/full");
        #[cfg(not(target_os = "linux"))]
        let full = |_: &Path| Err(io::Error::from(io::ErrorKind::StorageFull));
        let err = write_stream(
            &destination::Folder::select(dir.path()).unwrap(),
            "speech.txt".into(),
            TXT,
            rx,
            &progress,
            &mut at,
            full,
            None,
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::StorageFull);
        assert_eq!(at, 1234);
        assert!(!path.exists());
    }

    #[test]
    fn a_slow_or_dead_worker_does_not_block_the_sender() {
        for dead in [false, true] {
            let (tx, rx) = sync_channel(1);
            let out = Output {
                source: "mic".into(),
                kind: TXT,
                tx,
                progress: Arc::new(Progress::new()),
            };
            let packet = |at| Packet { at, end: at + 1, data: Data::Text("line".into(), None, crate::plugin::MAX_CHAIN_TIMEOUT) };
            out.send(packet(1));
            if dead {
                drop(rx)
            }
            out.send(packet(5));
            assert_eq!(out.progress.missing.load(Relaxed), 5);
        }
    }

    #[test]
    fn warnings_outlive_success_history_and_only_displayed_results_are_acknowledged() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let complete = |id, at| {
            core.delivery.files.state.lock().unwrap().batches.push(Batch {
                id, results: vec![(format!("save-{id}"), Arc::new(AtomicU64::new(at)))], workers: vec![],
            });
        };
        complete(1, 123);
        let shown = core.file_status().warning_ids;
        assert_eq!(shown, [1]);
        for id in 2..=6 { complete(id, GOOD); }
        complete(7, 456);
        let status = core.file_status();
        assert_eq!(status.finished, [4, 5, 6]);
        assert_eq!(status.gaps, [("save-1".into(), 123), ("save-7".into(), 456)]);
        core.acknowledge_file_warnings(&shown);
        assert_eq!(core.file_status().gaps, [("save-7".into(), 456)]);
        core.acknowledge_file_warnings(&status.warning_ids);
        assert!(core.file_status().gaps.is_empty());
    }

    #[test]
    fn neither_screen_can_restart_saving_while_a_stop_is_pending() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut p = core.default_project().duplicate("copy".into());
        p.files[1] = TXT;
        let p = core.save_project(p).unwrap();
        assert!(core.select_project(p.clone(), core.delivery_epoch()));
        core.start_files(&p, dir.path(), core.delivery_epoch()).unwrap();
        let vr = core.hold_file_starts();
        let epoch = core.revoke_delivery();
        assert!(!core.saving_files());
        assert!(core.start_files(&p, dir.path(), epoch).is_err());
        let desktop = core.hold_file_starts();
        drop(vr);
        assert!(core.file_status().stopping);
        assert!(core.start_files(&p, dir.path(), epoch).is_err());
        drop(desktop);
        core.start_files(&p, dir.path(), epoch).unwrap();
        core.stop_files();
    }

    #[test]
    fn each_run_reports_its_own_publication() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut p = core.default_project().duplicate("copy".into());
        p.files[1] = TXT;
        let p = core.save_project(p).unwrap();
        assert!(core.select_project(p.clone(), core.delivery_epoch()));
        core.start_files(&p, dir.path(), core.delivery_epoch()).unwrap();
        let first = core.file_status().active.unwrap();
        core.stop_files();
        core.start_files(&p, dir.path(), core.delivery_epoch()).unwrap();
        let second = core.file_status().active.unwrap();
        assert_ne!(first, second);
        core.file_text("chat", Instant::now(), None, Some("second"), false);
        core.stop_files();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let status = core.file_status();
            if status.finished.contains(&second) {
                break;
            }
            assert!(status.finalizing.contains(&second));
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(wait_for(dir.path(), "chat.txt"), b"second\n");
    }

    #[test]
    fn delayed_chat_speech_cannot_cross_a_recording_restart() {
        let dir = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut p = core.default_project().duplicate("copy".into());
        p.files[1] = WAV;
        let p = core.save_project(p).unwrap();
        assert!(core.select_project(p.clone(), core.delivery_epoch()));
        let spoken = Arc::new(Mutex::new(Vec::new()));
        let events = spoken.clone();
        core.set_message_hooks(None, Some(Arc::new(move |event| {
            events.lock().unwrap().push(event.file_run);
            Ok(())
        })));
        let chat = |text| {
            spoken.lock().unwrap().clear();
            core.process_message(&crate::controller::messages::CHAT, text, None, None, None, None);
            let events = spoken.lock().unwrap();
            assert!(!events.is_empty(), "live speech must still be requested");
            assert!(events.iter().all(|id| *id == events[0]));
            events[0]
        };
        let before = chat("before");
        assert_eq!(before, None);
        core.start_files(&p, dir.path(), core.delivery_epoch()).unwrap();
        let first = chat("first");
        assert_eq!(first, core.file_status().active);
        core.stop_files();
        core.start_files(&p, second.path(), core.delivery_epoch()).unwrap();
        let current = chat("current");
        assert_ne!(first, current);
        let audio = AudioFrame::mono(vec![42; 800], 8000).unwrap();
        // A proxy reply uses the chat playback bus during this very run, but
        // does not enter the typed message pipeline or receive its consent.
        let proxy = astarot_tts::SpeechMessageEvent::new("proxy", astarot_tts::Source::Chat, "reply");
        core.file_audio(proxy.source.as_str(), proxy.timestamp_ns, proxy.file_run, Some(&audio));
        core.file_audio(proxy.source.as_str(), proxy.timestamp_ns, proxy.file_run, None);
        for id in [before, first, current] {
            core.file_audio("chat", i64::MAX, id, Some(&audio));
        }
        core.stop_files();
        assert_eq!(&wait_for(second.path(), "chat.wav")[44..], audio.pcm());
        assert!(core.incomplete_files().is_empty());
    }

    #[test]
    fn a_wav_name_collision_keeps_all_samples_and_does_not_report_missing_audio() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut p = core.default_project().duplicate("copy".into());
        p.files[1] = WAV;
        let p = core.save_project(p).unwrap();
        assert!(core.select_project(p.clone(), core.delivery_epoch()));
        let old = dir.path().join("astarot-old.wav.part");
        fs::write(&old, b"untouched").unwrap();
        core.start_files(&p, dir.path(), core.delivery_epoch()).unwrap();
        let name = core.delivery.files.state.lock().unwrap().batches[0].results[0].0.clone();
        let id = core.file_status().active;
        let audio = AudioFrame::mono(vec![42; 14400], 24000).unwrap();
        for _ in 0..3 {
            core.file_audio("chat", i64::MAX, id, Some(&audio));
        }
        fs::create_dir(dir.path().join(&name)).unwrap();
        core.stop_files();
        core.finish_files();
        let folder = destination::Folder::select(dir.path()).unwrap();
        let parent = folder.open().unwrap();
        let parts = folder.parts(&parent).unwrap();
        let part = format!("{name}.part");
        let wav = fs::read(folder.path(&parts).join(&part)).unwrap();
        assert_eq!(&wav[44..], audio.pcm().repeat(3));
        assert_eq!(wav.len(), 43244);
        let status = core.file_status();
        assert!(status.finished.is_empty());
        assert!(status.gaps.is_empty(), "{:?}", status.gaps);
        assert_eq!(status.finalize_failed, [part.clone()]);
        assert_eq!(status.warning_ids, [id.unwrap()]);
        core.acknowledge_file_warnings(&status.warning_ids);
        assert!(core.file_status().warning_ids.is_empty());
        assert_eq!(fs::read(&old).unwrap(), b"untouched");
        assert_eq!(fs::read(folder.path(&parts).join(&part)).unwrap(), wav);
    }

    #[test]
    fn interrupted_speech_publishes_only_the_received_pcm_and_keeps_text_live() {
        for received in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let core = core(dir.path(), Services::default());
            let mut p = core.default_project().duplicate("copy".into());
            p.files[1] = TXT | WAV;
            let p = core.save_project(p).unwrap();
            assert!(core.select_project(p.clone(), core.delivery_epoch()));
            core.start_files(&p, dir.path(), core.delivery_epoch()).unwrap();
            let id = core.file_status().active;
            let audio = AudioFrame::mono(vec![42; 800], 8000).unwrap();
            if received {
                for _ in 0..3 {
                    core.file_audio("chat", i64::MAX, id, Some(&audio));
                }
            }
            core.file_audio("chat", i64::MAX, id, None);
            core.file_audio("chat", i64::MAX, id, Some(&audio));
            core.file_text("chat", Instant::now(), None, Some("next"), false);
            core.stop_files();
            core.finish_files();
            let status = core.file_status();
            assert_eq!(status.gaps.len(), 1);
            assert!(status.finished.is_empty());
            assert_eq!(status.partial.len(), usize::from(received));
            assert_eq!(status.no_audio.len(), usize::from(!received));
            assert_eq!(wait_for(dir.path(), "chat.txt"), b"next\n");
            assert!(unfinished(dir.path()).unwrap().names.is_empty());
            if received {
                assert_eq!(status.partial[0], status.gaps[0].0);
                let wav = wait_for(dir.path(), "chat.wav");
                assert_eq!(&wav[44..], audio.pcm().repeat(3));
                assert_eq!(&wav[4..8], &2436u32.to_le_bytes());
                assert_eq!(&wav[40..44], &2400u32.to_le_bytes());
            } else {
                assert_eq!(status.no_audio[0], status.gaps[0].0);
                assert!(!dir.path().join(&status.gaps[0].0).exists());
            }
        }
    }

    #[test]
    fn an_audio_overflow_does_not_stop_text_or_change_the_selected_plan() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path(), Services::default());
        let mut p = core.default_project().duplicate("copy".into());
        p.files[1] = TXT | WAV;
        let p = core.save_project(p).unwrap();
        assert!(core.select_project(p.clone(), core.delivery_epoch()));
        core.start_files(&p, dir.path(), core.delivery_epoch()).unwrap();
        core.file_audio("chat", i64::MAX, core.file_status().active, Some(&AudioFrame::mono(vec![0; 32002], 8000).unwrap()));
        assert!(core.saving_files());
        assert!(core.incomplete_files()[0].0.ends_with("chat.wav"));
        assert!(core.file_status().no_audio.is_empty());
        core.process_message(&crate::controller::messages::CHAT, "next", None, None, None, None);
        core.stop_files();
        assert_eq!(wait_for(dir.path(), "chat.txt"), b"next\n");
        assert_eq!(core.active_project(), Some(p));
    }
}
