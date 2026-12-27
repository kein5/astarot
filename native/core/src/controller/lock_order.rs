//! The order the core takes its locks in (#1344).
//!
//! 1. A request runs under its endpoint's lock key ([`crate::dispatch::canonical_lock_key`])
//!    while its handler runs. The dispatcher never runs two requests of one key together, and a
//!    handler never waits for another request, so the keys do not nest: whatever a handler takes
//!    below is taken under one key at most. The start-up, the end of the run and the parts' own
//!    threads run under no key.
//! 2. The core's own locks come next, in the order of [`Level`]: a thread that holds one of them
//!    takes only locks of a later level. Taking the same one twice is out of order too (a
//!    [`std::sync::Mutex`] would wait for itself).
//! 3. The microphone arbiter comes last ([`super::microphone`]). Part-specific locks
//!    have their own nesting rules, outside the checks in rule 2. In realtime recognition,
//!    `following[source]` serializes restarts and can enclose toggle and state. Publishing a
//!    switch takes toggle before state. Settings writes take settings_lock before state,
//!    with credential_lock between them when changing a remote key. A legacy cloud
//!    recognizer can also take credential_lock under the source and Legacy locks.
//!    Do not acquire those outer locks while holding credential_lock.
//!
//! Debug builds check rule 2: an [`OrderedMutex`] taken out of order panics with both levels,
//! instead of waiting for a lock that may never come free. Release builds do not check.

use std::ops::{Deref, DerefMut};
use std::sync::{LockResult, Mutex, MutexGuard, PoisonError};
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

/// The core's own locks, outermost first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Level {
    /// The end of the run's guard (`Core::shut_down`), held while every part stops: each part's
    /// stop takes the locks below.
    Shutdown,
    /// Talk AI's session (`Core::talk_ai`). A request stops the session under it after a
    /// change of its settings.
    TalkSession,
    /// A key, its URL and its models change together (`Core::credential_lock`), and a model
    /// choice is checked against them. A key accepted under it updates the translation engines,
    /// which takes the language lock. Two writers do not take it. The read of an LM Studio or
    /// Ollama model list keeps the list as recent, and takes turns with saving and checking the
    /// server's URL by the server's lock key only. Start-up writes before the requests that write
    /// the same values run: they wait for it to end, all but the tab's engine choice and that read
    /// of a model list, which can run once start-up has put in the server's session
    /// (`docs/spec/atomicity.md`, RW-31 and RW-34).
    Credentials,
    /// An engine change can follow a credential change and can adjust the languages.
    TranscriptionEngine,
    /// The language and engine settings change together (`Core::language_lock`).
    Language,
    /// The VR windows' saved settings (`Core::vr_window_lock`).
    VrWindows,
    /// Sending usage events starts and stops under it, together with the writes of the switch
    /// and the notice's answer it follows (`Core::telemetry_lock`). Nothing of the core's is
    /// taken under it; the end of the run takes it after the guard of the stop, and lets it go
    /// before it waits for sending to stop.
    Telemetry,
}

/// A [`Mutex`] at a [`Level`] of the core's lock order.
pub(crate) struct OrderedMutex<T> {
    /// Checked in debug builds only.
    #[cfg(debug_assertions)]
    level: Level,
    /// How many threads have asked for it and not got it yet: a test that holds the lock waits
    /// until another thread asks for it, and only then checks what that thread has not done.
    #[cfg(test)]
    waiting: AtomicUsize,
    inner: Mutex<T>,
}

/// The guard of an [`OrderedMutex`].
pub(crate) struct OrderedGuard<'a, T> {
    guard: MutexGuard<'a, T>,
    #[cfg(debug_assertions)]
    level: Level,
}

impl<T> OrderedMutex<T> {
    pub(crate) const fn new(level: Level, value: T) -> Self {
        #[cfg(not(debug_assertions))]
        let _ = level;
        Self {
            #[cfg(debug_assertions)]
            level,
            #[cfg(test)]
            waiting: AtomicUsize::new(0),
            inner: Mutex::new(value),
        }
    }

    /// [`Mutex::lock`], checked against the locks this thread holds in debug builds.
    pub(crate) fn lock(&self) -> LockResult<OrderedGuard<'_, T>> {
        #[cfg(debug_assertions)]
        held::enter(self.level);
        let wrap = |guard| OrderedGuard {
            guard,
            #[cfg(debug_assertions)]
            level: self.level,
        };
        #[cfg(test)]
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let locked = self.inner.lock();
        #[cfg(test)]
        self.waiting.fetch_sub(1, Ordering::SeqCst);
        match locked {
            Ok(guard) => Ok(wrap(guard)),
            Err(poisoned) => Err(PoisonError::new(wrap(poisoned.into_inner()))),
        }
    }

    /// How many threads wait for it now.
    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        self.waiting.load(Ordering::SeqCst)
    }
}

impl<T: Default> OrderedMutex<T> {
    pub(crate) fn at(level: Level) -> Self {
        Self::new(level, T::default())
    }
}

impl<T> Deref for OrderedGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> DerefMut for OrderedGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

#[cfg(debug_assertions)]
impl<T> Drop for OrderedGuard<'_, T> {
    fn drop(&mut self) {
        held::leave(self.level);
    }
}

/// The levels this thread holds, in the order it took them.
#[cfg(debug_assertions)]
mod held {
    use super::Level;
    use std::cell::RefCell;

    thread_local! {
        static HELD: RefCell<Vec<Level>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn enter(level: Level) {
        HELD.with_borrow_mut(|held| {
            // The guards this thread holds are let go as the panic unwinds them.
            if let Some(last) = held.iter().max().filter(|last| **last >= level) {
                panic!("lock order (#1344): {level:?} taken while {last:?} is held; see controller/lock_order.rs");
            }
            held.push(level);
        });
    }

    pub(super) fn leave(level: Level) {
        HELD.with_borrow_mut(|held| {
            if let Some(at) = held.iter().rposition(|held| *held == level) {
                held.remove(at);
            }
        });
    }

    #[cfg(test)]
    pub(super) fn now() -> Vec<Level> {
        HELD.with_borrow(Vec::clone)
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;

    #[test]
    fn locks_taken_in_order_are_let_go_in_any_order() {
        let talk = OrderedMutex::<()>::at(Level::TalkSession);
        let credentials = OrderedMutex::<()>::at(Level::Credentials);
        let language = OrderedMutex::<()>::at(Level::Language);
        let t = talk.lock().unwrap();
        let c = credentials.lock().unwrap();
        let l = language.lock().unwrap();
        assert_eq!(held::now(), [Level::TalkSession, Level::Credentials, Level::Language]);
        drop(c);
        assert_eq!(held::now(), [Level::TalkSession, Level::Language]);
        drop(t);
        drop(l);
        assert!(held::now().is_empty());
        // Free again: the same locks in order, once more.
        let _c = credentials.lock().unwrap();
        let _l = language.lock().unwrap();
    }

    #[test]
    fn a_lock_taken_out_of_order_panics_before_it_waits() {
        let (credentials, language) = (OrderedMutex::<()>::at(Level::Credentials), OrderedMutex::<()>::at(Level::Language));
        let taken = std::thread::spawn(move || {
            let _l = language.lock().unwrap();
            let _c = credentials.lock().unwrap();
        })
        .join();
        let message = taken.expect_err("out of order");
        let message = message.downcast_ref::<String>().expect("a formatted message");
        assert!(message.contains("Credentials taken while Language is held"), "{message}");
    }

    #[test]
    fn the_same_lock_twice_panics_instead_of_waiting_for_itself() {
        let shutdown = OrderedMutex::<()>::at(Level::Shutdown);
        let taken = std::thread::spawn(move || {
            let _first = shutdown.lock().unwrap();
            let _second = shutdown.lock().unwrap();
        })
        .join();
        assert!(taken.is_err());
    }

    #[test]
    fn a_poisoned_lock_still_gives_its_guard() {
        let lock = std::sync::Arc::new(OrderedMutex::new(Level::VrWindows, 1));
        let poisoner = std::sync::Arc::clone(&lock);
        let _ = std::thread::spawn(move || {
            let _guard = poisoner.lock().unwrap();
            panic!("poisons the lock");
        })
        .join();
        let guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(*guard, 1);
        drop(guard);
        assert!(held::now().is_empty());
    }
}
