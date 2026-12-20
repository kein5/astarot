use super::{Grant, registry};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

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
    children: BTreeMap<String, (String, Child)>,
    busy: BTreeSet<String>,
    failures: BTreeMap<(u64, String), Fault>,
}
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
pub(crate) struct Host(Arc<Mutex<State>>);
impl Host {
    pub(crate) fn reset_if(&self, stopped: bool, current: impl FnOnce() -> bool) -> bool {
        let mut s = self.0.lock().unwrap();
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
        if !stopped {
            s.failures.clear()
        }
        true
    }
    pub(super) fn cancel_installation(&self, installation: &str) {
        let mut s = self.0.lock().unwrap();
        s.children.retain(|_, (owner, child)| {
            if owner != installation {
                return true;
            }
            terminate(child);
            false
        });
    }
    pub(super) fn fault(&self, plan: u64, node: &str) -> Option<Fault> {
        self.0
            .lock()
            .unwrap()
            .failures
            .get(&(plan, node.into()))
            .copied()
    }
    pub(super) fn branch(&self, root: PathBuf, grant: Grant, log: Arc<crate::log::Log>) -> Branch {
        Branch {
            root,
            grant,
            log,
            host: self.clone(),
            generation: self.0.lock().unwrap().generation,
        }
    }
}
pub(crate) struct Branch {
    log: Arc<crate::log::Log>,
    root: PathBuf,
    grant: Grant,
    host: Host,
    generation: u64,
}
impl Branch {
    pub(crate) fn run(&self, text: &str) -> Result<String, Fault> {
        let key = (self.grant.plan(), self.grant.node().to_owned());
        {
            let mut state = self.host.0.lock().unwrap();
            if state.generation != self.generation || state.stopped {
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
        let mut state = self.host.0.lock().unwrap();
        if state.generation != self.generation || state.stopped {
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
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
            if let Some(root) = std::env::var_os("SystemRoot") {
                command.env("SystemRoot", root);
            }
        }
        let node = self.grant.node();
        let deadline = Instant::now() + TIMEOUT;
        let (mut stdin, stdout) = {
            let mut s = self.host.0.lock().unwrap();
            if s.stopped || s.generation != self.generation {
                return Err(Fault::Stopped);
            }
            if let Some(f) = s.failures.get(&(self.grant.plan(), node.into())) {
                return Err(*f);
            }
            if !exe.is_file() {
                return Err(Fault::Permission);
            }
            let mut child = command.spawn().map_err(|_| Fault::Exit)?;
            let pipes = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
            s.children.insert(
                node.into(),
                (self.grant.entry().installation.clone(), child),
            );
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
            for _ in 0..2 {
                if let Some(bytes) = rx
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .map_err(|_| Fault::Timeout)?
                    .map_err(|_| Fault::Exit)?
                {
                    if bytes.len() > LIMIT {
                        return Err(Fault::Size);
                    }
                    output = bytes;
                }
            }
            loop {
                let mut s = self.host.0.lock().unwrap();
                if s.generation != self.generation {
                    return Err(Fault::Stopped);
                }
                let (_, child) = s.children.get_mut(node).ok_or(Fault::Stopped)?;
                if let Some(status) = child.try_wait().map_err(|_| Fault::Exit)? {
                    s.children.remove(node);
                    if !status.success() {
                        return Err(Fault::Exit);
                    }
                    break;
                }
                drop(s);
                if Instant::now() >= deadline {
                    return Err(Fault::Timeout);
                }
                thread::sleep(Duration::from_millis(3));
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
        let mut s = self.host.0.lock().unwrap();
        if s.generation == self.generation
            && let Some((_, mut child)) = s.children.remove(node)
        {
            terminate(&mut child)
        }
        result
    }
}
