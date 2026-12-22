//! The servers of the app, one per profile ([`crate::profiles::PROFILES`]), with the generations
//! that keep a late Stop or a late end from acting on a newer start.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::server::{Health, Hooks, Launch, Placed, SpeechServer, State};
use crate::settings::{Profile, StartOptions};
use crate::Code;

/// A profile's state, with the generation a start has to name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileState {
    pub health: Health,
    pub generation: u64,
}

struct Slot {
    owner: Option<(u64, Arc<SpeechServer>)>,
    generation: u64,
    /// Unlike the public generation, a run does not change on Stop or end.
    run: Option<u64>,
}

struct Shared {
    closed: bool,
    /// One per profile, in [`Profile::ALL`] order.
    slots: [Slot; Profile::ALL.len()],
    next_owner: u64,
    /// The latest `auto` start among the owners a later start has replaced, by owner id: whether
    /// it computes on the CPU ([`SpeechServers::auto_on_cpu`]).
    replaced_auto: Option<(u64, bool)>,
}

type EndHook = Box<dyn Fn(Profile, u64) + Send + Sync>;
type ServerHooks = Box<dyn Fn(Profile) -> Hooks + Send + Sync>;

struct Inner {
    launch: Launch,
    shared: Mutex<Shared>,
    on_end: Option<EndHook>,
    hooks: Option<ServerHooks>,
}

pub struct SpeechServers {
    inner: Arc<Inner>,
}

impl SpeechServers {
    /// `on_end(profile, run)` is told once when the server of that run ended by itself.
    pub fn new(launch: Launch, on_end: Option<EndHook>) -> SpeechServers {
        SpeechServers::with_hooks(launch, on_end, None)
    }

    /// `hooks(profile)` gives each new server its failure, listener and device hooks; its
    /// `on_end` is replaced by this owner's.
    pub fn with_hooks(launch: Launch, on_end: Option<EndHook>, hooks: Option<ServerHooks>) -> SpeechServers {
        let slot = || Slot { owner: None, generation: 0, run: None };
        let shared = Shared { closed: false, slots: std::array::from_fn(|_| slot()), next_owner: 0, replaced_auto: None };
        SpeechServers { inner: Arc::new(Inner { launch, shared: Mutex::new(shared), on_end, hooks }) }
    }

    pub fn state(&self) -> [(Profile, ProfileState); Profile::ALL.len()] {
        let shared = self.inner.shared.lock().unwrap();
        Profile::ALL.map(|profile| (profile, Self::state_of(&shared, profile)))
    }

    /// One profile's state, as [`SpeechServers::state`] gives it.
    pub fn profile_state(&self, profile: Profile) -> ProfileState {
        Self::state_of(&self.inner.shared.lock().unwrap(), profile)
    }

    fn state_of(shared: &Shared, profile: Profile) -> ProfileState {
        let slot = &shared.slots[profile.index()];
        let health = slot.owner.as_ref().map_or_else(Health::stopped, |(_, owner)| owner.health());
        ProfileState { health, generation: slot.generation }
    }

    /// Start an optional preview for this exact microphone server run. Its private
    /// endpoint is never returned by `binding` and it receives no profile callbacks.
    pub fn start_preview(&self, run: u64) -> Result<crate::server::PreviewServer, Code> {
        let shared = self.inner.shared.lock().unwrap();
        let slot = &shared.slots[Profile::Asr.index()];
        if shared.closed || slot.run != Some(run) || slot.generation != run {
            return Err(Code::SpeechServerStaleStart);
        }
        slot.owner.as_ref().ok_or(Code::SpeechServerNotReady)?.1.start_preview()
    }

    /// The address of a ready server.
    pub fn binding(&self, profile: Profile) -> Result<String, Code> {
        let shared = self.inner.shared.lock().unwrap();
        let health = shared.slots[profile.index()].owner.as_ref().map(|(_, owner)| owner.health());
        match health {
            Some(Health { state: State::Ready, base_url: Some(url), .. }) if !shared.closed => Ok(url),
            _ => Err(Code::SpeechServerNotReady),
        }
    }

    /// The file that run `run` of `profile` could not read ([`Code::SpeechServerModelUnreadable`]),
    /// from the start options its owner gave that run (#517), for the owner to lead to the file's
    /// download again. None when the profile's last run is another one (a newer start's options
    /// are not the failed run's), or when that run did not fail so.
    pub fn unreadable_file(&self, profile: Profile, run: u64) -> Option<String> {
        let shared = self.inner.shared.lock().unwrap();
        let slot = &shared.slots[profile.index()];
        if slot.run != Some(run) {
            return None;
        }
        slot.owner.as_ref()?.1.unreadable_file()
    }

    pub fn current_run(&self, profile: Profile) -> Option<u64> {
        self.inner.shared.lock().unwrap().slots[profile.index()].run
    }

    /// What the server of `profile` loads and where it computes, while it runs (preparing, ready
    /// or stopping, as its memory is still held); None while it is stopped or has failed.
    pub fn placed(&self, profile: Profile) -> Option<Placed> {
        let shared = self.inner.shared.lock().unwrap();
        let (_, owner) = shared.slots[profile.index()].owner.as_ref()?;
        (!matches!(owner.health().state, State::Stopped | State::Failed)).then(|| owner.placed())
    }

    /// Whether the latest start that asked for `auto` computes on the CPU: an `auto` start on
    /// this PC chooses the same until a GPU, a driver or a Vulkan loader comes or goes (on Linux,
    /// the CPU build when the Vulkan build lists no device, [`Code::SpeechServerCpuFallback`]).
    /// A run that has ended still tells it, also once a start that asked for another device has
    /// taken its place. False before any `auto` start has chosen its build.
    pub fn auto_on_cpu(&self) -> bool {
        let shared = self.inner.shared.lock().unwrap();
        shared
            .slots
            .iter()
            .filter_map(|slot| slot.owner.as_ref())
            .filter_map(|(id, owner)| owner.placed().auto_on_cpu.map(|on_cpu| (*id, on_cpu)))
            .chain(shared.replaced_auto)
            .max_by_key(|(id, _)| *id)
            .is_some_and(|(_, on_cpu)| on_cpu)
    }

    /// Start `profile`. `expected_generation` is the one `state` showed the caller: a
    /// start decided on an older state is refused.
    pub fn start(&self, profile: Profile, options: StartOptions, expected_generation: u64) -> Result<(), Code> {
        let mut shared = self.inner.shared.lock().unwrap();
        if shared.closed {
            return Err(Code::SpeechServerClosed);
        }
        if expected_generation != shared.slots[profile.index()].generation {
            return Err(Code::SpeechServerStaleStart);
        }
        if let Some((_, old)) = &shared.slots[profile.index()].owner {
            if matches!(old.health().state, State::Ready | State::Preparing) || !old.close(Duration::ZERO) {
                return Err(Code::SpeechServerBusy);
            }
        }
        // The owner this start replaces still tells where its `auto` start went.
        let replaced = shared.slots[profile.index()].owner.as_ref().and_then(|(id, old)| old.placed().auto_on_cpu.map(|on_cpu| (*id, on_cpu)));
        if let Some((id, on_cpu)) = replaced
            && shared.replaced_auto.is_none_or(|(latest, _)| latest < id)
        {
            shared.replaced_auto = Some((id, on_cpu));
        }
        let run = shared.slots[profile.index()].generation + 1;
        let id = shared.next_owner;
        shared.next_owner += 1;
        let mut hooks = self.inner.hooks.as_ref().map_or_else(Hooks::default, |hooks| hooks(profile));
        let inner = Arc::downgrade(&self.inner);
        let notified = std::sync::atomic::AtomicBool::new(false);
        hooks.on_end = Some(Box::new(move |profile| {
            let Some(inner) = inner.upgrade() else { return };
            {
                let mut shared = inner.shared.lock().unwrap();
                let slot = &mut shared.slots[profile.index()];
                // An end is told once, and only while this server is still the profile's.
                if slot.owner.as_ref().map(|(owner, _)| *owner) != Some(id)
                    || notified.swap(true, std::sync::atomic::Ordering::SeqCst)
                {
                    return;
                }
                slot.generation += 1;
            }
            if let Some(on_end) = &inner.on_end {
                on_end(profile, run);
            }
        }));
        let owner = Arc::new(SpeechServer::new(profile, options, self.inner.launch.clone(), hooks));
        let slot = &mut shared.slots[profile.index()];
        slot.owner = Some((id, owner.clone()));
        slot.generation += 1;
        slot.run = Some(run);
        if let Err(error) = owner.start() {
            // No worker exists to run the end hook. Keep its failed health for diagnostics.
            slot.run = None;
            slot.generation += 1;
            return Err(error);
        }
        Ok(())
    }

    /// Stop `profile`. With a generation, stop only that exact start: a caller that owns
    /// one run must not stop a newer server the user started after it ended. `on_stop`
    /// is told the run that was stopped.
    pub fn stop(
        &self,
        profile: Profile,
        generation: Option<u64>,
        on_stop: Option<&dyn Fn(Profile, Option<u64>)>,
    ) -> bool {
        let run = {
            let mut shared = self.inner.shared.lock().unwrap();
            let slot = &mut shared.slots[profile.index()];
            if generation.is_some_and(|generation| generation != slot.generation) {
                return false;
            }
            slot.generation += 1;
            if let Some((_, owner)) = &slot.owner {
                owner.stop();
            }
            slot.run
        };
        // The stopped run is carried across the unlocked notification; a new Start or a
        // late child cleanup must not turn this into another run's end.
        if let Some(on_stop) = on_stop {
            on_stop(profile, run);
        }
        true
    }

    /// Stop every server and refuse new starts. True when every child is known to be gone.
    pub fn close(&self, timeout: Duration) -> bool {
        self.end_owners(timeout, None, || true, |_, _| {})
    }

    /// Return the first owner ID that a later start could receive.
    pub fn next_owner(&self) -> u64 {
        self.inner.shared.lock().unwrap().next_owner
    }

    /// Only affect children that belonged to this stop request.
    pub fn stop_before(&self, limit: u64, timeout: Duration, current: impl FnOnce() -> bool,
        notify: impl Fn(Profile, Option<u64>)) -> bool {
        self.end_owners(timeout, Some(limit), current, notify)
    }

    fn end_owners(&self, timeout: Duration, limit: Option<u64>, current: impl FnOnce() -> bool,
        notify: impl Fn(Profile, Option<u64>)) -> bool {
        let deadline = Instant::now() + timeout;
        let owners: Vec<_> = {
            let mut shared = self.inner.shared.lock().unwrap();
            if !current() { return false; }
            shared.closed |= limit.is_none();
            Profile::ALL.into_iter().filter_map(|profile| {
                let slot = &mut shared.slots[profile.index()];
                if let Some((id, _)) = &slot.owner && limit.is_some_and(|n| *id >= n) {
                    return None;
                }
                slot.generation += 1;
                slot.owner.as_ref().map(|(_, owner)| (profile, slot.run, owner.clone()))
            }).collect()
        };
        for (profile, run, owner) in &owners {
            owner.stop();
            notify(*profile, *run);
        }
        // Every owner is closed, also after one of them could not be confirmed.
        let mut confirmed = true;
        for (_, _, owner) in &owners {
            confirmed &= owner.close(deadline.saturating_duration_since(Instant::now()));
        }
        confirmed
    }
}
