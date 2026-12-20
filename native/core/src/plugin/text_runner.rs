use super::{Grant, registry};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex, RwLock, mpsc},
    thread,
    time::{Duration, Instant},
};

#[cfg(windows)]
use astarot_ops::process::OwnedChild as Child;
#[cfg(not(windows))]
use std::process::Child;

const LIMIT: usize = 65536;
const TIMEOUT: Duration = Duration::from_secs(2);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Permission,
    Size,
    Timeout,
    Exit,
    Output,
    Stopped,
    Busy,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    text: String,
}

#[derive(Default)]
struct State {
    generation: u64,
    stopped: bool,
    closing: bool,
    retired: BTreeSet<String>,
    children: BTreeMap<String, (Grant, Child)>,
    busy: BTreeSet<String>,
    failures: BTreeMap<(u64, String), Fault>,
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
fn terminate(child: &mut Child) {
    // Removal drops OwnedChild, reaps the process and closes its kill-on-close job.
    child.kill();
}
#[cfg(not(windows))]
fn terminate(child: &mut Child) {
    #[cfg(unix)]
    // SAFETY: the child starts a new process group, and is still owned here.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}
impl Drop for State {
    fn drop(&mut self) {
        for (_, child) in self.children.values_mut() {
            terminate(child)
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
}
impl Host {
    pub(crate) fn save_permissions(
        &self,
        root: &std::path::Path,
        previous: &super::Project,
        draft: &super::Project,
        save: impl FnOnce() -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        let removed = |g: &Grant| {
            previous.graph.grants.get(g.node()) == Some(g)
                && draft.graph.grants.get(g.node()) != Some(g)
        };
        if draft.graph.pending_plugins.is_empty() && !previous.graph.grants.values().any(removed) {
            return save();
        }
        let _recording = self.recording.write().unwrap();
        let mut state = self.state.lock().unwrap();
        let file = root.join("consent.json");
        let (old, before) = registry::load::<Vec<Grant>>(&file)?;
        let mut grants = before.clone();
        grants.retain(|g| {
            !removed(g) && !(g.plan() == draft.id && draft.graph.pending_plugins.contains(g.node()))
        });
        for id in &draft.graph.pending_plugins {
            grants.push(
                draft
                    .graph
                    .grants
                    .get(id)
                    .ok_or(std::io::ErrorKind::PermissionDenied)?
                    .clone(),
            );
        }
        registry::save(&file, old.as_ref(), &grants)?;
        if let Err(error) = save() {
            // Compare before restoring so a concurrent permission update wins.
            registry::save(&file, Some(&serde_json::to_value(&grants)?), &before)?;
            return Err(error);
        }
        // A child can already have exited while its result is still waiting for OSC.
        for grant in previous.graph.grants.values().filter(|g| removed(g)) {
            state
                .failures
                .insert((grant.plan(), grant.node().into()), Fault::Permission);
        }
        state.children.retain(|_, (grant, child)| {
            if !removed(grant) {
                return true;
            }
            terminate(child);
            false
        });
        Ok(())
    }

    pub(crate) fn begin_shutdown(&self) {
        let mut state = self.state.lock().unwrap();
        state.closing = true;
        state.children.retain(|_, (grant, child)| {
            if grant.sink() != "core.chatbox" {
                return true;
            }
            terminate(child);
            false
        });
    }

    pub(crate) fn reset_if(&self, stopped: bool, current: impl FnOnce() -> bool) -> bool {
        let mut s = self.state.lock().unwrap();
        // A concurrent delivery stop must win even after the plan's epoch changed.
        if !current() {
            return false;
        }
        s.generation = s.generation.wrapping_add(1);
        s.stopped = stopped;
        for (_, child) in s.children.values_mut() {
            terminate(child)
        }
        s.children.clear();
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
        s.children.retain(|_, (owner, child)| {
            if owner.entry().installation != installation {
                return true;
            }
            terminate(child);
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
        grant: Grant,
        log: Arc<crate::log::Log>,
        config: Arc<crate::config::Config>,
    ) -> Branch {
        Branch {
            root,
            grant,
            log,
            config,
            host: self.clone(),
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
    grant: Grant,
    host: Host,
    generation: u64,
}
impl Branch {
    fn stopped(&self, state: &State) -> bool {
        state.generation != self.generation
            || state.stopped
            || state.retired.contains(&self.grant.entry().installation)
            || (state.closing && self.grant.sink() == "core.chatbox")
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
            || state
                .failures
                .contains_key(&(self.grant.plan(), self.grant.node().into()))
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
        if self.grant.check(&self.root).is_err() {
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
    pub(crate) fn run(&self, text: &str) -> Result<String, Fault> {
        let key = (self.grant.plan(), self.grant.node().to_owned());
        {
            let mut state = self.host.state.lock().unwrap();
            if self.stopped(&state) {
                return Err(Fault::Stopped);
            }
            if let Some(fault) = state.failures.get(&key) {
                return Err(*fault);
            }
            if !state.busy.insert(key.1.clone()) {
                state.failures.insert(key, Fault::Busy);
                return Err(Fault::Busy);
            }
        }
        let result = self.exchange(text);
        #[cfg(test)]
        if let Some(hook) = &self.after_exchange {
            hook();
        }
        let mut state = self.host.state.lock().unwrap();
        if self.stopped(&state) {
            return Err(Fault::Stopped);
        }
        state.busy.remove(&key.1);
        if let Err(fault) = result {
            self.log.step(
                "Final text plugin stopped",
                Some(&serde_json::json!({"plan":key.0,"reason":format!("{fault:?}")})),
            );
            state.failures.entry(key.clone()).or_insert(fault);
        }
        if let Some(fault) = state.failures.get(&key) {
            return Err(*fault);
        }
        result
    }
    fn exchange(&self, text: &str) -> Result<String, Fault> {
        if text.len() > LIMIT {
            return Err(Fault::Size);
        }
        let mut input =
            serde_json::to_vec(&Frame { text: text.into() }).map_err(|_| Fault::Output)?;
        input.push(b'\n');
        if input.len() > LIMIT {
            return Err(Fault::Size);
        }
        let work = self
            .root
            .join(&self.grant.entry().installation)
            .join("work");
        let exe = self
            .grant
            .check(&self.root)
            .map_err(|_| Fault::Permission)?;
        registry::directory(&work).map_err(|_| Fault::Permission)?;
        #[cfg(windows)]
        let (exe, work) = windows_paths(exe, work)?;
        let mut command = Command::new(&exe);
        command
            .current_dir(work)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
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
        let node = self.grant.node();
        let deadline = Instant::now() + TIMEOUT;
        let (mut stdin, stdout) = {
            let mut s = self.host.state.lock().unwrap();
            if self.stopped(&s) {
                return Err(Fault::Stopped);
            }
            if let Some(f) = s.failures.get(&(self.grant.plan(), node.into())) {
                return Err(*f);
            }
            // Serialize final admission with revocation. Never hold this lock over pipe I/O.
            self.grant
                .check(&self.root)
                .map_err(|_| Fault::Permission)?;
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
            s.children.insert(node.into(), (self.grant.clone(), child));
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
                let mut s = self.host.state.lock().unwrap();
                if s.generation != self.generation {
                    return Err(Fault::Stopped);
                }
                let (_, child) = s.children.get_mut(node).ok_or(Fault::Stopped)?;
                if let Some(status) = child.try_wait().map_err(|_| Fault::Exit)? {
                    // try_wait reaped the leader. Helpers may still own files in the group.
                    #[cfg(unix)]
                    // SAFETY: signal only the process group created for this invocation.
                    unsafe {
                        libc::kill(-(child.id() as i32), libc::SIGKILL);
                    }
                    s.children.remove(node);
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
            let frame: Frame = serde_json::from_slice(&output).map_err(|_| Fault::Output)?;
            self.grant
                .check(&self.root)
                .map_err(|_| Fault::Permission)?;
            Ok(frame.text)
        })();
        let mut s = self.host.state.lock().unwrap();
        if s.generation == self.generation
            && let Some((_, mut child)) = s.children.remove(node)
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
