use super::{
    MAX_CHAIN_TIMEOUT, Route, STAGE_TIMEOUT, registry,
    resident::{ResidentHandle, ResidentSignal, SignalCallback},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{ChildStdin, ChildStdout, Command, Stdio},
    sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, mpsc},
    thread,
    time::{Duration, Instant},
};

#[cfg(windows)]
pub(super) use astarot_ops::process::OwnedChild as Child;
#[cfg(not(windows))]
pub(super) use std::process::Child;

pub(super) const LIMIT: usize = 65536;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Permission,
    /// The workflow was saved with other connections for the node.
    Rewired,
    Size,
    Timeout,
    Exit,
    Output,
    Stopped,
    Busy,
}
#[derive(Serialize)]
struct RequestFrame<'a> {
    text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    node: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<&'a BTreeMap<String, serde_json::Value>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResponseFrame {
    text: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SinkResponseFrame {
    #[serde(default)]
    #[allow(dead_code)]
    text: Option<String>,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) media_armed: BTreeSet<String>,
    pub(super) media: BTreeMap<(u64, String), super::stream::Running>,
    pub(super) generation: u64,
    pub(super) stopped: bool,
    pub(super) closing: bool,
    pub(super) retired: BTreeSet<String>,
    /// Each running one-shot program, by workflow and node, tagged with its owning generation.
    children: BTreeMap<(u64, String), (u64, Route, Child)>,
    /// Each running resident `protocol: 3` program, by workflow and node (ADR-034).
    pub(super) residents: BTreeMap<(u64, String), ResidentHandle>,
    /// Nodes currently executing a stage, mapped to the generation that claimed the slot.
    busy: BTreeMap<String, u64>,
    pub(super) failures: BTreeMap<(u64, String), Fault>,
}

/// Per-message coordination cache for shared upstream plugin stages across sibling output branches.
///
/// Deduplicates identical `(node_id, input_text)` invocations and serializes differing inputs to
/// the same node within one message so fan-out branches never race each other into [`Fault::Busy`].
#[derive(Default)]
pub(crate) struct StageCache {
    nodes: Mutex<BTreeMap<String, Arc<NodeStageCache>>>,
}

#[derive(Default)]
struct NodeStageCache {
    state: Mutex<NodeCacheState>,
    ready: Condvar,
}

#[derive(Default)]
struct NodeCacheState {
    in_flight: bool,
    results: BTreeMap<String, Result<String, Fault>>,
}

struct InFlightGuard<'a> {
    cache: &'a NodeStageCache,
    completed: bool,
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        if !self.completed {
            let mut s = self.cache.state.lock().unwrap();
            s.in_flight = false;
            self.cache.ready.notify_all();
        }
    }
}

impl StageCache {
    fn node_cache(&self, node_id: &str) -> Arc<NodeStageCache> {
        let mut nodes = self.nodes.lock().unwrap();
        nodes
            .entry(node_id.to_owned())
            .or_insert_with(|| Arc::new(NodeStageCache::default()))
            .clone()
    }
}
// Keep the approved program and its helpers in the group owned by this
// invocation. This is a lifetime rule for native helpers, not a sandbox.
#[cfg(target_os = "linux")]
fn keep_process_group() -> std::io::Result<()> {
    use libc::{sock_filter, sock_fprog};
    const fn instruction(code: u32, k: u32, jt: u8) -> sock_filter {
        sock_filter {
            code: code as u16,
            jt,
            jf: 0,
            k,
        }
    }
    let equal = libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K;
    let ret = libc::BPF_RET | libc::BPF_K;
    // seccomp_data.nr is the first 32-bit word. Both comparisons jump to
    // EPERM, leaving ordinary fork, exec and file/pipe operations unchanged.
    let mut filter = [
        // On the distributed Linux x64 build, accept only the native ABI.
        // seccomp_data.arch follows nr. Reject other syscall tables before
        // interpreting their numbers (AUDIT_ARCH_X86_64 and __X32_SYSCALL_BIT).
        #[cfg(target_arch = "x86_64")]
        instruction(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, 4, 0),
        #[cfg(target_arch = "x86_64")]
        instruction(equal, 0xc000_003e, 1),
        #[cfg(target_arch = "x86_64")]
        instruction(ret, libc::SECCOMP_RET_ERRNO | libc::EPERM as u32, 0),
        instruction(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, 0, 0),
        #[cfg(target_arch = "x86_64")]
        instruction(libc::BPF_JMP | libc::BPF_JSET | libc::BPF_K, 0x4000_0000, 3),
        instruction(equal, libc::SYS_setsid as u32, 2),
        instruction(equal, libc::SYS_setpgid as u32, 1),
        instruction(ret, libc::SECCOMP_RET_ALLOW, 0),
        instruction(ret, libc::SECCOMP_RET_ERRNO | libc::EPERM as u32, 0),
    ];
    let program = sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_mut_ptr(),
    };
    // SAFETY: only the post-fork child is affected. The kernel copies the
    // program synchronously while both stack allocations are live.
    unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) < 0
            || libc::prctl(
                libc::PR_SET_SECCOMP,
                libc::SECCOMP_MODE_FILTER,
                &program,
                0,
                0,
            ) < 0
        {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn terminate(child: &mut Child) {
    // Removal drops OwnedChild, reaps the process and closes its kill-on-close job.
    child.kill();
}
#[cfg(not(windows))]
pub(super) fn terminate(child: &mut Child) {
    #[cfg(unix)]
    // SAFETY: the child starts a new process group, and is still owned here.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Spawns one approved plugin copy with OS lifetime isolation, stripped environment, discarded
/// stderr, and per-node side-separated working directory. Used by both one-shot and resident
/// runners.
pub(super) fn spawn_isolated(
    root: &Path,
    plan: u64,
    route: &Route,
) -> Result<(Child, ChildStdin, ChildStdout), Fault> {
    let work = route.work(root, plan);
    let entry = route.entry();
    let exe = entry.permitted(root).map_err(|_| Fault::Permission)?;
    let files_dir = entry.files_dir(root).map_err(|_| Fault::Permission)?;
    for folder in work.parent().into_iter().chain([work.as_path()]) {
        registry::directory(folder).map_err(|_| Fault::Permission)?;
    }
    #[cfg(windows)]
    let (exe, work) = windows_paths(exe, work)?;
    if !exe.is_file() {
        return Err(Fault::Permission);
    }
    spawn_program(exe, work, files_dir, false)
}

pub(super) fn spawn_program(exe: PathBuf, work: PathBuf, files_dir: Option<PathBuf>, offline: bool) -> Result<(Child, ChildStdin, ChildStdout), Fault> {
    let mut command = Command::new(&exe);
    if offline {
        super::stream::isolate(&mut command, &exe)?;
    }
    command
        .current_dir(work)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(files_dir) = files_dir {
        command.env("ASTAROT_PLUGIN_FILES_DIR", files_dir);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
        #[cfg(target_os = "linux")]
        // SAFETY: the hook runs after the process group is set and before
        // exec. It uses only stack data and direct kernel operations.
        unsafe {
            command.pre_exec(keep_process_group);
        }
    }
    #[cfg(windows)]
    {
        if let Some(sys_root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", sys_root);
        }
    }
    #[cfg(windows)]
    let (child, stdin, stdout) = {
        let child = Child::spawn(command).map_err(|_| Fault::Exit)?;
        let stdin = child.take_stdin().ok_or(Fault::Exit)?;
        let stdout = child.take_stdout().ok_or(Fault::Exit)?;
        (child, stdin, stdout)
    };
    #[cfg(not(windows))]
    let (child, stdin, stdout) = {
        let mut child = command.spawn().map_err(|_| Fault::Exit)?;
        let stdin = child.stdin.take().ok_or(Fault::Exit)?;
        let stdout = child.stdout.take().ok_or(Fault::Exit)?;
        (child, stdin, stdout)
    };
    Ok((child, stdin, stdout))
}

impl Drop for State {
    fn drop(&mut self) {
        for (_, _, child) in self.children.values_mut() {
            terminate(child)
        }
        for resident in self.residents.values_mut() {
            resident.kill_with_fault(Fault::Stopped);
        }
    }
}
#[derive(Default, Clone)]
pub(crate) struct Host {
    state: Arc<Mutex<State>>,
    // Serialize permission changes with individual cue writes. Stop must still
    // be able to acquire state while the filesystem is blocked.
    recording: Arc<RwLock<()>>,
    pub(super) registry: Arc<Mutex<()>>,
    pub(super) catalog: Arc<Mutex<super::catalog::CatalogRuntime>>,
    resident_cb: Arc<Mutex<Option<SignalCallback>>>,
}
impl Host {
    pub(super) fn lock_state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub(super) fn set_resident_callback_inner(&self, cb: Option<SignalCallback>) {
        *self.resident_cb.lock().unwrap() = cb;
    }

    pub(super) fn is_resident_live(
        &self,
        generation: u64,
        plan: u64,
        node: &str,
        installation: &str,
    ) -> bool {
        let s = self.state.lock().unwrap();
        let key = (plan, node.to_owned());
        s.generation == generation
            && !s.stopped
            && !s.closing
            && !s.retired.contains(installation)
            && !s.failures.contains_key(&key)
            && s.residents
                .get(&key)
                .is_some_and(|h| h.generation == generation)
    }

    pub(super) fn emit_resident_signal(
        &self,
        generation: u64,
        plan: u64,
        node: &str,
        installation: &str,
        signal: ResidentSignal,
    ) {
        if !self.is_resident_live(generation, plan, node, installation) {
            return;
        }
        let cb = self.resident_cb.lock().unwrap().clone();
        if let Some(cb) = cb {
            cb(signal);
        }
    }

    pub(super) fn latch_resident_fault(
        &self,
        generation: u64,
        plan: u64,
        node: &str,
        plugin_id: &str,
        fault: Fault,
        log: &Arc<crate::log::Log>,
    ) {
        let should_notify = {
            let mut s = self.state.lock().unwrap();
            let key = (plan, node.to_owned());
            if s.generation != generation {
                return;
            }
            if let Some(mut handle) = s.residents.remove(&key) {
                handle.kill_with_fault(fault);
            }
            if s.stopped || s.closing {
                false
            } else {
                let inserted = !s.failures.contains_key(&key);
                s.failures.entry(key).or_insert(fault);
                inserted
            }
        };
        if should_notify {
            log.step(
                "Resident plugin stopped",
                Some(&serde_json::json!({
                    "plan": plan,
                    "node": node,
                    "plugin": plugin_id,
                    "reason": format!("{fault:?}"),
                })),
            );
            let cb = self.resident_cb.lock().unwrap().clone();
            if let Some(cb) = cb {
                cb(ResidentSignal::Fault {
                    plan,
                    node: node.to_owned(),
                    plugin_id: plugin_id.to_owned(),
                    fault,
                });
            }
        }
    }
    /// Saves a workflow. What its plugins had on the way with connections it no longer has is
    /// not delivered, and the nodes stay stopped until the workflow is applied again.
    pub(crate) fn save_routes(
        &self,
        previous: &super::Project,
        draft: &super::Project,
        save: impl FnOnce() -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        if previous.graph != draft.graph {
            self.lock_state().media.retain(|(plan, _), _| *plan != previous.id);
        }
        let rewired: Vec<_> = previous
            .graph
            .plugin_routes()
            .filter(|old| {
                !matches!(
                    draft.graph.plugin_route(old.node()),
                    Some(Ok(new)) if old.same_wiring(&new)
                )
            })
            .collect();
        if rewired.is_empty() {
            return save();
        }
        let _recording = self.recording.write().unwrap();
        let mut state = self.state.lock().unwrap();
        save()?;
        for route in &rewired {
            let key = (previous.id, route.node().into());
            // A copy of this workflow has the same routes. It keeps running.
            if let Some((_, _, mut child)) = state.children.remove(&key) {
                terminate(&mut child);
            }
            if let Some(mut resident) = state.residents.remove(&key) {
                resident.kill_with_fault(Fault::Rewired);
            }
            // A child can already have exited while its result is still waiting for OSC.
            state.failures.insert(key, Fault::Rewired);
        }
        Ok(())
    }

    pub(crate) fn begin_shutdown(&self) {
        let mut state = self.state.lock().unwrap();
        state.closing = true;
        state.media.clear();
        state.children.retain(|_, (_, route, child)| {
            if route.is_recording_only() {
                return true;
            }
            terminate(child);
            false
        });
        for resident in state.residents.values_mut() {
            resident.kill_with_fault(Fault::Stopped);
        }
        state.residents.clear();
    }

    pub(crate) fn reset_if(&self, stopped: bool, current: impl FnOnce() -> bool) -> bool {
        let mut s = self.state.lock().unwrap();
        // A concurrent delivery stop must win even after the plan's epoch changed.
        if !current() {
            return false;
        }
        s.generation = s.generation.wrapping_add(1);
        s.stopped = stopped;
        if !stopped { s.media_armed.clear(); }
        s.media.clear();
        for (_, _, child) in s.children.values_mut() {
            terminate(child)
        }
        s.children.clear();
        for resident in s.residents.values_mut() {
            resident.kill_with_fault(Fault::Stopped);
        }
        s.residents.clear();
        s.busy.clear();
        // A plan switch invalidates existing branches, but a concurrent removal
        // can still have its old entry on disk. Never wait for that edit on Stop.
        if self.registry.try_lock().is_ok() {
            s.retired.clear();
        }
        if !stopped {
            s.failures.clear()
        }
        true
    }
    pub(super) fn cancel_installation(&self, installation: &str) {
        // A finished child may have results waiting for OSC or a file write.
        // Take the same locks, in the same order, as a permission change.
        let _recording = self.recording.write().unwrap();
        let mut s = self.state.lock().unwrap();
        s.retired.insert(installation.into());
        s.media.retain(|_, v| v.installation != installation);
        s.children.retain(|_, (_, owner, child)| {
            if owner.entry().installation != installation {
                return true;
            }
            terminate(child);
            false
        });
        s.residents.retain(|_, resident| {
            if resident.route.entry().installation != installation {
                return true;
            }
            resident.kill_with_fault(Fault::Permission);
            false
        });
    }
    pub(super) fn fault(&self, plan: u64, node: &str) -> Option<Fault> {
        self.state
            .lock()
            .unwrap()
            .failures
            .get(&(plan, node.into()))
            .copied()
    }
    pub(super) fn branch(
        &self,
        root: PathBuf,
        plan: u64,
        routes: Vec<Route>,
        log: Arc<crate::log::Log>,
        config: Arc<crate::config::Config>,
    ) -> Branch {
        debug_assert!(!routes.is_empty());
        Branch {
            root,
            plan,
            routes,
            guard_routes: Vec::new(),
            log,
            config,
            host: self.clone(),
            cache: None,
            cancel: None,
            #[cfg(test)]
            before_spawn: None,
            #[cfg(test)]
            after_exchange: None,
            #[cfg(test)]
            before_file_write: None,
            #[cfg(test)]
            after_file_guard: None,
            #[cfg(test)]
            before_publish: None,
            generation: self.state.lock().unwrap().generation,
        }
    }
}
pub(crate) struct Branch {
    #[cfg(test)]
    pub(crate) before_spawn: Option<Box<dyn Fn() + Send + Sync>>,
    #[cfg(test)]
    pub(crate) after_exchange: Option<Box<dyn Fn() + Send + Sync>>,
    #[cfg(test)]
    pub(crate) before_file_write: Option<Box<dyn Fn() + Send + Sync>>,
    #[cfg(test)]
    pub(crate) after_file_guard: Option<Box<dyn Fn() + Send + Sync>>,
    #[cfg(test)]
    pub(crate) before_publish: Option<Box<dyn Fn() + Send + Sync>>,
    log: Arc<crate::log::Log>,
    config: Arc<crate::config::Config>,
    root: PathBuf,
    plan: u64,
    routes: Vec<Route>,
    /// Upstream plugin dependencies (e.g. pre-translation stages) checked at delivery and
    /// publication time without being re-executed by this branch.
    guard_routes: Vec<Route>,
    host: Host,
    cache: Option<Arc<StageCache>>,
    cancel: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    generation: u64,
}
impl Branch {
    /// Attaches upstream dependency routes that must stay valid through delivery without being
    /// executed by this branch.
    pub(crate) fn with_guard_routes(mut self, routes: Vec<Route>) -> Self {
        self.guard_routes = routes;
        self
    }
    /// Attaches a per-message [`StageCache`] so sibling output branches share upstream stage results.
    pub(crate) fn with_cache(mut self, cache: Arc<StageCache>) -> Self {
        self.cache = Some(cache);
        self
    }
    /// Attaches a message-level liveness predicate (returns `true` while still valid).
    pub(crate) fn with_cancel(mut self, alive: Arc<dyn Fn() -> bool + Send + Sync>) -> Self {
        self.cancel = Some(alive);
        self
    }
    fn is_cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(|alive| !alive())
    }
    fn key_of(&self, route: &Route) -> (u64, String) {
        (self.plan, route.node().into())
    }
    fn stopped_route(&self, route: &Route, state: &State) -> bool {
        state.generation != self.generation
            || state.stopped
            || state.retired.contains(&route.entry().installation)
            || (state.closing && !route.is_recording_only())
    }
    fn stopped(&self, state: &State) -> bool {
        self.routes
            .iter()
            .chain(&self.guard_routes)
            .any(|r| self.stopped_route(r, state))
    }
    /// Checks authorization and faults across upstream dependencies and the route prefix carrying
    /// text into `stage_idx`.
    fn prefix_fault(&self, stage_idx: usize, state: &State) -> Option<Fault> {
        for r in self.guard_routes.iter().chain(&self.routes[..=stage_idx]) {
            if self.stopped_route(r, state) {
                return Some(Fault::Stopped);
            }
            if let Some(&fault) = state.failures.get(&self.key_of(r)) {
                return Some(fault);
            }
        }
        None
    }
    pub(crate) fn accepts_output(&self, text: &str) -> bool {
        !text.trim().is_empty()
            && !crate::controller::messages::word_filtered(
                &self.config.read_json(crate::config::keys::MIC_WORD_FILTER),
                text,
            )
    }
    // Acquire inside the OSC callback, after waiting for the order and OSC locks.
    // Keep the guard through dispatch so saving a disconnect cannot overtake it.
    pub(crate) fn delivery_guard(&self) -> Option<impl Drop + '_> {
        let state = self.host.state.lock().unwrap();
        if self.stopped(&state)
            || self
                .routes
                .iter()
                .chain(&self.guard_routes)
                .any(|r| state.failures.contains_key(&self.key_of(r)))
        {
            return None;
        }
        Some(state)
    }
    // Committed cues can finish draining on shutdown. Only a still-authorized
    // installation may make the file visible. Serialize that step with revocation.
    pub(crate) fn publication_guard(&self) -> std::io::Result<impl Drop + '_> {
        let recording = self.host.recording.read().unwrap();
        self.check_publication()?;
        let rewired = {
            let state = self.host.state.lock().unwrap();
            self.routes
                .iter()
                .chain(&self.guard_routes)
                .any(|r| state.failures.get(&self.key_of(r)) == Some(&Fault::Rewired))
        };
        if rewired
            || self
                .routes
                .iter()
                .chain(&self.guard_routes)
                .any(|r| r.entry().permitted(&self.root).is_err())
        {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        Ok(recording)
    }
    // The last check, after source verification, commits publication under
    // the same lock as reset_if. Stop never waits for the OS to create the link.
    pub(crate) fn check_publication(&self) -> std::io::Result<()> {
        let state = self.host.state.lock().unwrap();
        if self.stopped(&state) {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
    pub(crate) fn recording_guard(&self) -> Option<impl Drop + '_> {
        let recording = self.host.recording.read().unwrap();
        drop(self.delivery_guard()?);
        Some(recording)
    }
    /// Runs every plugin stage in this branch in serial order under [`MAX_CHAIN_TIMEOUT`].
    #[allow(dead_code)]
    pub(crate) fn run(&self, text: &str) -> Result<String, Fault> {
        self.run_with_budget_and_cache(text, MAX_CHAIN_TIMEOUT, self.cache.as_ref())
            .map(|(out, _)| out)
    }
    /// Runs every plugin stage in this branch using an explicit per-message [`StageCache`]
    /// within `budget` (capped at [`MAX_CHAIN_TIMEOUT`]).
    pub(crate) fn run_with_cache_and_budget(
        &self,
        text: &str,
        budget: Duration,
        cache: Option<&Arc<StageCache>>,
    ) -> Result<String, Fault> {
        self.run_with_budget_and_cache(text, budget, cache.or(self.cache.as_ref()))
            .map(|(out, _)| out)
    }
    /// Runs every plugin stage in this branch in serial order within `budget` (capped at
    /// [`MAX_CHAIN_TIMEOUT`]), returning `(output_text, remaining_budget)`.
    #[allow(dead_code)]
    pub(crate) fn run_with_budget(
        &self,
        text: &str,
        budget: Duration,
    ) -> Result<(String, Duration), Fault> {
        self.run_with_budget_and_cache(text, budget, self.cache.as_ref())
    }
    fn run_with_budget_and_cache(
        &self,
        text: &str,
        budget: Duration,
        cache: Option<&Arc<StageCache>>,
    ) -> Result<(String, Duration), Fault> {
        let chain_deadline = Instant::now() + budget.min(MAX_CHAIN_TIMEOUT);
        let mut current = text.to_owned();
        for idx in 0..self.routes.len() {
            current = self.run_stage(idx, &current, chain_deadline, cache)?;
        }
        Ok((
            current,
            chain_deadline.saturating_duration_since(Instant::now()),
        ))
    }
    /// Runs a branch ending in an output-only `text.sink` stage, discarding any output text.
    #[cfg(test)]
    pub(crate) fn run_sink(&self, text: &str) -> Result<(), Fault> {
        self.run_sink_with_budget(text, MAX_CHAIN_TIMEOUT)
    }
    /// Runs a sink branch within `budget` (capped at [`MAX_CHAIN_TIMEOUT`]).
    pub(crate) fn run_sink_with_budget(&self, text: &str, budget: Duration) -> Result<(), Fault> {
        let chain_deadline = Instant::now() + budget.min(MAX_CHAIN_TIMEOUT);
        let mut current = text.to_owned();
        let last_idx = self.routes.len().saturating_sub(1);
        for idx in 0..self.routes.len() {
            current = self.run_stage(idx, &current, chain_deadline, self.cache.as_ref())?;
            if idx < last_idx && !self.accepts_output(&current) {
                return Err(Fault::Output);
            }
        }
        Ok(())
    }
    fn run_stage(
        &self,
        stage_idx: usize,
        text: &str,
        chain_deadline: Instant,
        cache: Option<&Arc<StageCache>>,
    ) -> Result<String, Fault> {
        let route = &self.routes[stage_idx];
        if self.is_cancelled() {
            return Err(Fault::Stopped);
        }
        if let Some(cache) = cache
            && !route.is_sink()
        {
            let node_cache = cache.node_cache(route.node());
            let mut cs = node_cache.state.lock().unwrap();
            loop {
                if self.is_cancelled() {
                    return Err(Fault::Stopped);
                }
                if let Some(cached) = cs.results.get(text) {
                    let result = cached.clone();
                    drop(cs);
                    // Re-verify this branch's full prefix authorization before accepting a cached result.
                    let host_state = self.host.state.lock().unwrap();
                    if let Some(fault) = self.prefix_fault(stage_idx, &host_state) {
                        return Err(fault);
                    }
                    drop(host_state);
                    for r in &self.routes[..=stage_idx] {
                        r.entry()
                            .permitted(&self.root)
                            .map_err(|_| Fault::Permission)?;
                    }
                    return result;
                }
                if !cs.in_flight {
                    cs.in_flight = true;
                    break;
                }
                let host_state = self.host.state.lock().unwrap();
                if let Some(fault) = self.prefix_fault(stage_idx, &host_state) {
                    return Err(fault);
                }
                drop(host_state);
                let remaining = chain_deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(Fault::Timeout);
                }
                let wait = remaining.min(Duration::from_millis(5));
                cs = node_cache.ready.wait_timeout(cs, wait).unwrap().0;
            }
            drop(cs);
            let mut guard = InFlightGuard {
                cache: &node_cache,
                completed: false,
            };
            let result = self.execute_stage(stage_idx, text, chain_deadline);
            let mut cs = node_cache.state.lock().unwrap();
            if !(matches!(result, Err(Fault::Stopped)) && self.is_cancelled()) {
                cs.results.insert(text.to_owned(), result.clone());
            }
            cs.in_flight = false;
            guard.completed = true;
            node_cache.ready.notify_all();
            return result;
        }
        self.execute_stage(stage_idx, text, chain_deadline)
    }
    fn execute_stage(
        &self,
        stage_idx: usize,
        text: &str,
        chain_deadline: Instant,
    ) -> Result<String, Fault> {
        let route = &self.routes[stage_idx];
        let key = self.key_of(route);
        if self.is_cancelled() {
            return Err(Fault::Stopped);
        }
        {
            let mut state = self.host.state.lock().unwrap();
            if let Some(fault) = self.prefix_fault(stage_idx, &state) {
                return Err(fault);
            }
            if Instant::now() >= chain_deadline {
                state.failures.insert(key, Fault::Timeout);
                return Err(Fault::Timeout);
            }
            if state.busy.contains_key(&key.1) {
                state.failures.insert(key, Fault::Busy);
                return Err(Fault::Busy);
            }
            state.busy.insert(key.1.clone(), self.generation);
        }
        let result = self.exchange(stage_idx, text, chain_deadline);
        #[cfg(test)]
        if let Some(hook) = &self.after_exchange {
            hook();
        }
        let mut state = self.host.state.lock().unwrap();
        if state.busy.get(&key.1) == Some(&self.generation) {
            state.busy.remove(&key.1);
        }
        if self.is_cancelled() {
            return Err(Fault::Stopped);
        }
        if let Some(fault) = self.prefix_fault(stage_idx, &state) {
            return Err(fault);
        }
        if let Err(fault) = result {
            self.log.step(
                "Final text plugin stopped",
                Some(&serde_json::json!({
                    "plan": key.0,
                    "node": key.1,
                    "plugin": route.entry().manifest.id,
                    "declared_node": route.declared_node(),
                    "reason": format!("{fault:?}"),
                })),
            );
            state.failures.entry(key.clone()).or_insert(fault);
        }
        if let Some(fault) = state.failures.get(&key) {
            return Err(*fault);
        }
        result
    }
    fn exchange(
        &self,
        stage_idx: usize,
        text: &str,
        chain_deadline: Instant,
    ) -> Result<String, Fault> {
        let route = &self.routes[stage_idx];
        if route.is_resident() {
            let deadline = (Instant::now() + STAGE_TIMEOUT).min(chain_deadline);
            let client = self
                .host
                .ensure_resident(&self.root, self.plan, route, &self.log)?;
            let out = client.request_text(text, deadline)?;
            route
                .entry()
                .permitted(&self.root)
                .map_err(|_| Fault::Permission)?;
            return Ok(out);
        }
        if text.len() > LIMIT {
            return Err(Fault::Size);
        }
        let mut input = serde_json::to_vec(&RequestFrame {
            text,
            node: route.declared_node(),
            params: route.params(),
        })
        .map_err(|_| Fault::Output)?;
        input.push(b'\n');
        if input.len() > LIMIT {
            return Err(Fault::Size);
        }
        let work = route.work(&self.root, self.plan);
        let entry = route.entry();
        let exe = entry.permitted(&self.root).map_err(|_| Fault::Permission)?;
        let files_dir = entry
            .files_dir(&self.root)
            .map_err(|_| Fault::Permission)?;
        for folder in work.parent().into_iter().chain([work.as_path()]) {
            registry::directory(folder).map_err(|_| Fault::Permission)?;
        }
        #[cfg(windows)]
        let (exe, work) = windows_paths(exe, work)?;
        let mut command = Command::new(&exe);
        command
            .current_dir(work)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(files_dir) = files_dir {
            command.env("ASTAROT_PLUGIN_FILES_DIR", files_dir);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
            #[cfg(target_os = "linux")]
            // SAFETY: the hook runs after the process group is set and before
            // exec. It uses only stack data and direct kernel operations.
            unsafe {
                command.pre_exec(keep_process_group);
            }
        }
        #[cfg(windows)]
        {
            if let Some(root) = std::env::var_os("SystemRoot") {
                command.env("SystemRoot", root);
            }
        }
        #[cfg(test)]
        if let Some(hook) = &self.before_spawn {
            hook();
        }
        let key = self.key_of(route);
        let deadline = (Instant::now() + STAGE_TIMEOUT).min(chain_deadline);
        let (mut stdin, stdout) = {
            let mut s = self.host.state.lock().unwrap();
            if self.is_cancelled() {
                return Err(Fault::Stopped);
            }
            if let Some(f) = self.prefix_fault(stage_idx, &s) {
                return Err(f);
            }
            if Instant::now() >= deadline {
                return Err(Fault::Timeout);
            }
            // Serialize final admission for the entire chain prefix with revocation.
            // Never hold this lock over pipe I/O.
            for r in &self.routes[..=stage_idx] {
                r.entry().permitted(&self.root).map_err(|_| Fault::Permission)?;
            }
            if !exe.is_file() {
                return Err(Fault::Permission);
            }
            #[cfg(windows)]
            let (child, pipes) = {
                // Assign the suspended child to its job before it can start descendants.
                let child = Child::spawn(command).map_err(|_| Fault::Exit)?;
                let pipes = (child.take_stdin().unwrap(), child.take_stdout().unwrap());
                (child, pipes)
            };
            #[cfg(not(windows))]
            let (child, pipes) = {
                let mut child = command.spawn().map_err(|_| Fault::Exit)?;
                let pipes = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
                (child, pipes)
            };
            s.children
                .insert(key.clone(), (self.generation, route.clone(), child));
            pipes
        };
        // Neither a blocked write nor a child holding stdout open can prevent stop.
        let result = (|| {
            let (tx, rx) = mpsc::channel();
            let writer = tx.clone();
            thread::Builder::new()
                .spawn(move || {
                    let result = stdin.write_all(&input);
                    drop(stdin);
                    let _ = writer.send(result.map(|_| None));
                })
                .map_err(|_| Fault::Exit)?;
            thread::Builder::new()
                .spawn(move || {
                    let mut out = Vec::new();
                    let r = stdout.take((LIMIT + 1) as u64).read_to_end(&mut out);
                    let _ = tx.send(r.map(|_| Some(out)));
                })
                .map_err(|_| Fault::Exit)?;
            let mut output = Vec::new();
            let mut pending = 2;
            let mut receive = |message: std::io::Result<Option<Vec<u8>>>| {
                if let Some(bytes) = message.map_err(|_| Fault::Exit)? {
                    if bytes.len() > LIMIT {
                        return Err(Fault::Size);
                    }
                    output = bytes;
                }
                Ok(())
            };
            // Drain both pipes while polling the leader. An inherited pipe may
            // reach EOF only after we close the job or kill the remaining group.
            let status = loop {
                for message in rx.try_iter() {
                    receive(message)?;
                    pending -= 1;
                }
                if self.is_cancelled() {
                    return Err(Fault::Stopped);
                }
                let mut s = self.host.state.lock().unwrap();
                if s.generation != self.generation {
                    return Err(Fault::Stopped);
                }
                let (owner_gen, _, child) = s.children.get_mut(&key).ok_or(Fault::Stopped)?;
                if *owner_gen != self.generation {
                    return Err(Fault::Stopped);
                }
                if let Some(status) = child.try_wait().map_err(|_| Fault::Exit)? {
                    // try_wait reaped the leader. Helpers may still own files in the group.
                    #[cfg(unix)]
                    // SAFETY: signal only the process group created for this invocation.
                    unsafe {
                        libc::kill(-(child.id() as i32), libc::SIGKILL);
                    }
                    s.children.remove(&key);
                    break status;
                }
                drop(s);
                if Instant::now() >= deadline {
                    return Err(Fault::Timeout);
                }
                thread::sleep(Duration::from_millis(3));
            };
            for _ in 0..pending {
                let message = rx
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .map_err(|_| Fault::Timeout)?;
                receive(message)?;
            }
            if !status.success() {
                return Err(Fault::Exit);
            }
            // Serde also accepts positional arrays for structs. The protocol requires an object.
            if output.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
                return Err(Fault::Output);
            }
            let text_out = if route.is_sink() {
                let _frame: SinkResponseFrame =
                    serde_json::from_slice(&output).map_err(|_| Fault::Output)?;
                String::new()
            } else {
                let frame: ResponseFrame =
                    serde_json::from_slice(&output).map_err(|_| Fault::Output)?;
                frame.text
            };
            entry.permitted(&self.root).map_err(|_| Fault::Permission)?;
            Ok(text_out)
        })();
        let mut s = self.host.state.lock().unwrap();
        if s.generation == self.generation
            && s.children
                .get(&key)
                .is_some_and(|(owner_gen, _, _)| *owner_gen == self.generation)
            && let Some((_, _, mut child)) = s.children.remove(&key)
        {
            terminate(&mut child)
        }
        result
    }
}

#[cfg(windows)]
fn windows_paths(exe: PathBuf, work: PathBuf) -> Result<(PathBuf, PathBuf), Fault> {
    use std::os::windows::ffi::OsStrExt;
    // CreateProcess accepts an extended executable path but limits the current
    // directory to MAX_PATH. Never fall back to the host's working directory.
    let long = |p: &PathBuf| p.as_os_str().encode_wide().count() >= 260;
    let exe = if long(&exe) {
        exe.canonicalize().map_err(|_| Fault::Permission)?
    } else {
        exe
    };
    if !long(&work) {
        return Ok((exe, work));
    }
    let full = work.canonicalize().map_err(|_| Fault::Permission)?;
    let short = full
        .to_str()
        .and_then(crate::log::short_name)
        .map(PathBuf::from)
        .ok_or(Fault::Exit)?;
    if long(&short) || short.canonicalize().ok().as_ref() != Some(&full) {
        return Err(Fault::Exit);
    }
    Ok((exe, short))
}
