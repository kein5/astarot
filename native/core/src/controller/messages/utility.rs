//! Built-in text flow-control and utility node runtime (`core.rate_limit`, `core.debounce`).
//!
//! Each utility node runs locally inside the core process without blocking the message pipeline:
//! - Immediate pass/drop decisions evaluate inline with a per-message [`UtilityEvalCache`] so a
//!   shared upstream node fanning out to multiple sinks runs once per message.
//! - Deferred items (such as `core.rate_limit` in `queue` mode) are scheduled on a single lazily
//!   spawned non-blocking [`DelayScheduler`] thread and are cancelled immediately on `Stop all`,
//!   workflow switch, or [`Core`](crate::controller::Core) drop.
//! - Time is supplied through [`UtilityClock`] so unit and integration tests can advance virtual
//!   time deterministically without sleeping.

use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::plan::free_graph::{
    COUNTER_KIND, DEBOUNCE_KIND, FreeGraph, GraphNode, LANGUAGE_DETECT_KIND, PHRASE_SOURCE_KIND,
    RANDOM_CHOICE_KIND, RATE_LIMIT_KIND, SLEEP_KIND, SWITCH_KIND, TEXT_REPLACE_KIND,
    TEXT_SPLIT_KIND, TEXT_TEMPLATE_KIND, TOGGLE_GATE_KIND, is_text_utility_kind,
};
use super::plan::runtimes;

/// Maximum pending queued messages allowed per rate-limit node before overflow drops.
pub const MAX_QUEUED_PER_NODE: u64 = 16;

/// Maximum chunks produced by a single `core.text_split` evaluation.
pub const MAX_SPLIT_CHUNKS: usize = 16;

/// Maximum distinct recent messages tracked per debounce node before pruning.
const MAX_DEBOUNCE_ENTRIES: usize = 128;

/// Per-message metadata available to text-shaping utility nodes (e.g. `core.text_template`).
#[derive(Clone, Debug, Default)]
pub(crate) struct UtilityContext {
    pub(crate) speaker: String,
    pub(crate) language: String,
    pub(crate) time_hms: String,
}

impl UtilityContext {
    pub(crate) fn with_local_time(speaker: String, language: String) -> Self {
        let now = crate::local_time::now();
        let time_hms = format!("{:02}:{:02}:{:02}", now.hour(), now.minute(), now.second());
        Self { speaker, language, time_hms }
    }
}

/// Monotonic millisecond clock used by stateful utility nodes.
pub trait UtilityClock: Send + Sync {
    fn now_ms(&self) -> u64;
}

/// Production monotonic clock anchored at creation.
pub struct MonotonicUtilityClock {
    origin: Instant,
}

impl Default for MonotonicUtilityClock {
    fn default() -> Self {
        Self { origin: Instant::now() }
    }
}

impl UtilityClock for MonotonicUtilityClock {
    fn now_ms(&self) -> u64 {
        self.origin.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
    }
}

/// Deterministic clock for tests.
#[cfg(test)]
#[derive(Default)]
pub struct FakeUtilityClock {
    now: std::sync::atomic::AtomicU64,
}

#[cfg(test)]
impl FakeUtilityClock {
    pub fn new(start_ms: u64) -> Self {
        Self { now: std::sync::atomic::AtomicU64::new(start_ms) }
    }

    pub fn advance(&self, delta_ms: u64) {
        self.now.fetch_add(delta_ms, std::sync::atomic::Ordering::AcqRel);
    }
}

#[cfg(test)]
impl UtilityClock for FakeUtilityClock {
    fn now_ms(&self) -> u64 {
        self.now.load(std::sync::atomic::Ordering::Acquire)
    }
}

/// Result of evaluating one or more utility nodes on a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UtilityOutcome {
    /// Forward these texts immediately.
    Immediate(Vec<String>),
    /// Forward each `(delay_ms, text)` via the non-blocking timer scheduler.
    Delayed(Vec<(u64, String)>),
    /// Intentionally suppressed by flow control (never an error).
    Dropped,
}

/// One step in a resolved utility chain, recording which outgoing ports of `node` lead to the
/// target branch (used by multi-output nodes such as `core.switch`).
#[derive(Clone, Debug)]
pub(crate) struct UtilityStep {
    pub(crate) node: GraphNode,
    pub(crate) allowed_ports: BTreeSet<String>,
}

/// Per-message deduplication cache so a utility node shared by multiple downstream branches
/// (for example `ASR -> Debounce -> {Chatbox, Caption}`) evaluates once per message using a
/// single consistent message timestamp.
pub(crate) struct UtilityEvalCache {
    base_now_ms: u64,
    entries: HashMap<(String, String, u64), UtilityOutcome>,
    switch_matches: HashMap<(String, String, u64), bool>,
}

impl UtilityEvalCache {
    pub(crate) fn new(base_now_ms: u64) -> Self {
        Self {
            base_now_ms,
            entries: HashMap::new(),
            switch_matches: HashMap::new(),
        }
    }
}

#[derive(Default)]
struct RateLimitState {
    last_passed_ms: Option<u64>,
    next_slot_ms: u64,
}

#[derive(Default)]
struct DebounceState {
    last_passed_ms: Option<u64>,
    recent_texts: BTreeMap<String, u64>,
}

#[derive(Default)]
struct NodeStates {
    rate_limits: HashMap<String, RateLimitState>,
    debounces: HashMap<String, DebounceState>,
    template_seqs: HashMap<String, u64>,
    counters: HashMap<String, u64>,
    gate_overrides: HashMap<String, bool>,
}

struct ScheduledTask {
    due: Instant,
    seq: u64,
    generation: u64,
    run: Box<dyn FnOnce() + Send + 'static>,
}

impl PartialEq for ScheduledTask {
    fn eq(&self, other: &Self) -> bool {
        self.due == other.due && self.seq == other.seq
    }
}

impl Eq for ScheduledTask {}

impl PartialOrd for ScheduledTask {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ScheduledTask {
    fn cmp(&self, other: &Self) -> Ordering {
        self.due.cmp(&other.due).then_with(|| self.seq.cmp(&other.seq))
    }
}

#[derive(Default)]
struct SchedulerInner {
    generation: u64,
    shutdown: bool,
    next_seq: u64,
    queue: BinaryHeap<Reverse<ScheduledTask>>,
}

/// Lazily-started single-thread timer wheel for non-blocking delayed message delivery.
struct DelayScheduler {
    shared: Arc<(Mutex<SchedulerInner>, Condvar)>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl Default for DelayScheduler {
    fn default() -> Self {
        Self {
            shared: Arc::new((Mutex::new(SchedulerInner::default()), Condvar::new())),
            worker: Mutex::new(None),
        }
    }
}

impl DelayScheduler {
    fn current_generation(&self) -> u64 {
        self.shared.0.lock().unwrap().generation
    }

    fn cancel_all(&self) {
        let mut inner = self.shared.0.lock().unwrap();
        inner.generation = inner.generation.wrapping_add(1);
        inner.queue.clear();
        self.shared.1.notify_all();
    }

    fn schedule(
        &self,
        delay: Duration,
        expected_generation: u64,
        run: impl FnOnce() + Send + 'static,
    ) -> bool {
        let mut inner = self.shared.0.lock().unwrap();
        if inner.shutdown || inner.generation != expected_generation {
            return false;
        }
        let seq = inner.next_seq;
        inner.next_seq = inner.next_seq.wrapping_add(1);
        inner.queue.push(Reverse(ScheduledTask {
            due: Instant::now() + delay,
            seq,
            generation: expected_generation,
            run: Box::new(run),
        }));
        self.shared.1.notify_one();
        drop(inner);

        let mut worker = self.worker.lock().unwrap();
        if worker.is_none() {
            let shared = Arc::clone(&self.shared);
            *worker = thread::Builder::new()
                .name("utility-timer".into())
                .spawn(move || scheduler_loop(shared))
                .ok();
        }
        true
    }

    #[cfg(test)]
    fn pending_len(&self) -> usize {
        self.shared.0.lock().unwrap().queue.len()
    }
}

impl Drop for DelayScheduler {
    fn drop(&mut self) {
        {
            let mut inner = self.shared.0.lock().unwrap();
            inner.shutdown = true;
            inner.generation = inner.generation.wrapping_add(1);
            inner.queue.clear();
            self.shared.1.notify_all();
        }
        if let Some(handle) = self.worker.lock().unwrap().take() {
            let _ = handle.join();
        }
    }
}

fn scheduler_loop(shared: Arc<(Mutex<SchedulerInner>, Condvar)>) {
    let (lock, condvar) = &*shared;
    loop {
        let task = {
            let mut inner = lock.lock().unwrap();
            loop {
                if inner.shutdown {
                    return;
                }
                let Some(Reverse(earliest)) = inner.queue.peek() else {
                    inner = condvar.wait(inner).unwrap();
                    continue;
                };
                let now = Instant::now();
                if earliest.due > now {
                    let wait = earliest.due.saturating_duration_since(now);
                    let (guard, _) = condvar.wait_timeout(inner, wait).unwrap();
                    inner = guard;
                    continue;
                }
                let Reverse(task) = inner.queue.pop().expect("peeked above");
                if task.generation == inner.generation && !inner.shutdown {
                    break task;
                }
            }
        };
        (task.run)();
    }
}

/// Core-owned runtime state for built-in utility nodes.
pub(crate) struct UtilityRuntime {
    clock: Mutex<Arc<dyn UtilityClock>>,
    states: Mutex<NodeStates>,
    scheduler: DelayScheduler,
}

impl Default for UtilityRuntime {
    fn default() -> Self {
        Self {
            clock: Mutex::new(Arc::new(MonotonicUtilityClock::default())),
            states: Mutex::new(NodeStates::default()),
            scheduler: DelayScheduler::default(),
        }
    }
}

impl UtilityRuntime {
    /// Cancels all pending delayed deliveries and resets per-node stateful windows.
    /// Called on `Stop all` (`revoke_delivery`) and when activating another workflow.
    pub(crate) fn reset(&self) {
        self.scheduler.cancel_all();
        let mut states = self.states.lock().unwrap();
        states.rate_limits.clear();
        states.debounces.clear();
        states.template_seqs.clear();
        states.counters.clear();
        states.gate_overrides.clear();
    }

    pub(crate) fn set_gate_open(&self, node_id: &str, open: bool) {
        self.states
            .lock()
            .unwrap()
            .gate_overrides
            .insert(node_id.to_owned(), open);
    }

    pub(crate) fn toggle_gate(&self, node_id: &str, default_open: bool) -> bool {
        let mut states = self.states.lock().unwrap();
        let current = states.gate_overrides.get(node_id).copied().unwrap_or(default_open);
        let next = !current;
        states.gate_overrides.insert(node_id.to_owned(), next);
        next
    }

    pub(crate) fn is_gate_open(&self, node_id: &str, default_open: bool) -> bool {
        self.states
            .lock()
            .unwrap()
            .gate_overrides
            .get(node_id)
            .copied()
            .unwrap_or(default_open)
    }

    pub(crate) fn generation(&self) -> u64 {
        self.scheduler.current_generation()
    }

    pub(crate) fn schedule(
        &self,
        delay: Duration,
        expected_generation: u64,
        run: impl FnOnce() + Send + 'static,
    ) -> bool {
        self.scheduler.schedule(delay, expected_generation, run)
    }

    #[cfg(test)]
    pub(crate) fn set_clock(&self, clock: Arc<dyn UtilityClock>) {
        *self.clock.lock().unwrap() = clock;
    }

    #[cfg(test)]
    pub(crate) fn pending_timers(&self) -> usize {
        self.scheduler.pending_len()
    }

    pub(crate) fn now_ms(&self) -> u64 {
        self.clock.lock().unwrap().now_ms()
    }

    pub(crate) fn begin_message_eval(&self) -> UtilityEvalCache {
        UtilityEvalCache::new(self.now_ms())
    }

    /// Evaluates an ordered chain of utility steps on `input`, deduplicating shared nodes through
    /// `cache`.
    pub(crate) fn evaluate_chain(
        &self,
        chain: &[UtilityStep],
        input: &str,
        ctx: &UtilityContext,
        cache: &mut UtilityEvalCache,
    ) -> UtilityOutcome {
        if chain.is_empty() {
            return UtilityOutcome::Immediate(vec![input.to_owned()]);
        }
        let base_now = cache.base_now_ms;
        let mut active_ctx = ctx.clone();
        let mut current: Vec<(u64, String)> = vec![(0, input.to_owned())];
        for step in chain {
            let mut next = Vec::new();
            for (delay_so_far, text) in current {
                let effective_now = base_now.saturating_add(delay_so_far);
                if step.node.kind == LANGUAGE_DETECT_KIND {
                    if let Some(detected) = detect_language(&text) {
                        active_ctx.language = detected.to_owned();
                    }
                    next.push((delay_so_far, text));
                    continue;
                }
                if step.node.kind == SWITCH_KIND {
                    let key = (step.node.id.clone(), text.clone(), delay_so_far);
                    let matched = *cache
                        .switch_matches
                        .entry(key)
                        .or_insert_with(|| evaluate_switch(&step.node, &text, &active_ctx));
                    let port = if matched { "match" } else { "else" };
                    if step.allowed_ports.is_empty() || step.allowed_ports.contains(port) {
                        next.push((delay_so_far, text));
                    }
                    continue;
                }
                let out = self.evaluate_node_cached(
                    &step.node,
                    &text,
                    delay_so_far,
                    effective_now,
                    &active_ctx,
                    cache,
                );
                match out {
                    UtilityOutcome::Immediate(outs) => {
                        for out in outs {
                            next.push((delay_so_far, out));
                        }
                    }
                    UtilityOutcome::Delayed(outs) => {
                        for (extra_delay, out) in outs {
                            next.push((delay_so_far.saturating_add(extra_delay), out));
                        }
                    }
                    UtilityOutcome::Dropped => {}
                }
            }
            if next.is_empty() {
                return UtilityOutcome::Dropped;
            }
            current = next;
        }
        if current.iter().all(|(delay, _)| *delay == 0) {
            UtilityOutcome::Immediate(current.into_iter().map(|(_, text)| text).collect())
        } else {
            UtilityOutcome::Delayed(current)
        }
    }

    fn evaluate_node_cached(
        &self,
        node: &GraphNode,
        text: &str,
        delay_so_far: u64,
        now_ms: u64,
        ctx: &UtilityContext,
        cache: &mut UtilityEvalCache,
    ) -> UtilityOutcome {
        let key = (node.id.clone(), text.to_owned(), delay_so_far);
        if let Some(cached) = cache.entries.get(&key) {
            return cached.clone();
        }
        let outcome = self.evaluate_node(node, text, now_ms, ctx);
        cache.entries.insert(key, outcome.clone());
        outcome
    }

    fn evaluate_node(
        &self,
        node: &GraphNode,
        text: &str,
        now_ms: u64,
        ctx: &UtilityContext,
    ) -> UtilityOutcome {
        match node.kind.as_str() {
            RATE_LIMIT_KIND => self.evaluate_rate_limit(node, text, now_ms),
            DEBOUNCE_KIND => self.evaluate_debounce(node, text, now_ms),
            TEXT_REPLACE_KIND => evaluate_text_replace(node, text),
            TEXT_TEMPLATE_KIND => self.evaluate_text_template(node, text, ctx),
            TEXT_SPLIT_KIND => evaluate_text_split(node, text),
            SLEEP_KIND => evaluate_sleep(node, text),
            COUNTER_KIND => self.evaluate_counter(node, text),
            TOGGLE_GATE_KIND => self.evaluate_toggle_gate(node, text),
            RANDOM_CHOICE_KIND => evaluate_random_choice(node, text),
            _ => UtilityOutcome::Immediate(vec![text.to_owned()]),
        }
    }

    fn evaluate_counter(&self, node: &GraphNode, text: &str) -> UtilityOutcome {
        let every = node.counter_every().max(1);
        let count = {
            let mut states = self.states.lock().unwrap();
            let entry = states.counters.entry(node.id.clone()).or_insert(0);
            *entry = entry.saturating_add(1);
            *entry
        };
        if count % every == 0 {
            UtilityOutcome::Immediate(vec![text.to_owned()])
        } else {
            UtilityOutcome::Dropped
        }
    }

    fn evaluate_toggle_gate(&self, node: &GraphNode, text: &str) -> UtilityOutcome {
        if self.is_gate_open(&node.id, node.gate_open()) {
            UtilityOutcome::Immediate(vec![text.to_owned()])
        } else {
            UtilityOutcome::Dropped
        }
    }

    fn evaluate_text_template(
        &self,
        node: &GraphNode,
        text: &str,
        ctx: &UtilityContext,
    ) -> UtilityOutcome {
        let seq = {
            let mut states = self.states.lock().unwrap();
            let entry = states.template_seqs.entry(node.id.clone()).or_insert(0);
            *entry = entry.saturating_add(1);
            *entry
        };
        let rendered = render_template(node.text_template(), text, ctx, seq);
        if rendered.trim().is_empty() {
            UtilityOutcome::Dropped
        } else {
            UtilityOutcome::Immediate(vec![rendered])
        }
    }

    fn evaluate_rate_limit(&self, node: &GraphNode, text: &str, now_ms: u64) -> UtilityOutcome {
        let interval_ms = node.rate_limit_interval_ms();
        let queue_mode = node.rate_limit_overflow() == "queue";
        let mut states = self.states.lock().unwrap();
        let state = states.rate_limits.entry(node.id.clone()).or_default();
        if state.last_passed_ms.is_none() || now_ms >= state.next_slot_ms {
            state.last_passed_ms = Some(now_ms);
            state.next_slot_ms = now_ms.saturating_add(interval_ms);
            return UtilityOutcome::Immediate(vec![text.to_owned()]);
        }
        if !queue_mode {
            return UtilityOutcome::Dropped;
        }
        let delay = state.next_slot_ms.saturating_sub(now_ms);
        if delay > interval_ms.saturating_mul(MAX_QUEUED_PER_NODE) {
            return UtilityOutcome::Dropped;
        }
        state.next_slot_ms = state.next_slot_ms.saturating_add(interval_ms);
        UtilityOutcome::Delayed(vec![(delay, text.to_owned())])
    }

    fn evaluate_debounce(&self, node: &GraphNode, text: &str, now_ms: u64) -> UtilityOutcome {
        let window_ms = node.debounce_window_ms();
        let any_mode = node.debounce_mode() == "any";
        let mut states = self.states.lock().unwrap();
        let state = states.debounces.entry(node.id.clone()).or_default();
        if any_mode {
            if let Some(prev) = state.last_passed_ms
                && now_ms.saturating_sub(prev) < window_ms
            {
                return UtilityOutcome::Dropped;
            }
            state.last_passed_ms = Some(now_ms);
            return UtilityOutcome::Immediate(vec![text.to_owned()]);
        }
        let normalized = text.trim();
        if let Some(&prev) = state.recent_texts.get(normalized)
            && now_ms.saturating_sub(prev) < window_ms
        {
            return UtilityOutcome::Dropped;
        }
        if state.recent_texts.len() >= MAX_DEBOUNCE_ENTRIES {
            state
                .recent_texts
                .retain(|_, &mut ts| now_ms.saturating_sub(ts) < window_ms);
            if state.recent_texts.len() >= MAX_DEBOUNCE_ENTRIES
                && let Some(oldest_key) = state
                    .recent_texts
                    .iter()
                    .min_by_key(|&(_, ts)| *ts)
                    .map(|(k, _)| k.clone())
            {
                state.recent_texts.remove(&oldest_key);
            }
        }
        state.recent_texts.insert(normalized.to_owned(), now_ms);
        state.last_passed_ms = Some(now_ms);
        UtilityOutcome::Immediate(vec![text.to_owned()])
    }
}

// ------------------------------------------------------------------------- pure text shapers

fn replace_case_insensitive(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return haystack.to_owned();
    }
    let hay_chars: Vec<char> = haystack.chars().collect();
    let needle_lower: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if needle_lower.is_empty() {
        return haystack.to_owned();
    }
    let hay_lower: Vec<char> = hay_chars
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    // Fast char-aligned case-insensitive replacement (safe for all UTF-8).
    let n_len = needle_lower.len();
    let mut out = String::with_capacity(haystack.len());
    let mut i = 0;
    while i < hay_chars.len() {
        if i + n_len <= hay_lower.len() && hay_lower[i..i + n_len] == needle_lower[..] {
            out.push_str(replacement);
            i += n_len;
        } else {
            out.push(hay_chars[i]);
            i += 1;
        }
    }
    out
}

fn evaluate_text_replace(node: &GraphNode, text: &str) -> UtilityOutcome {
    let mut current = text.to_owned();
    let find = node.text_find();
    if !find.is_empty() {
        let replacement = node.text_replace();
        if node.text_case_sensitive() {
            current = current.replace(find, replacement);
        } else {
            current = replace_case_insensitive(&current, find, replacement);
        }
    }
    let mask_raw = node.text_mask_words();
    if !mask_raw.trim().is_empty() {
        for word in mask_raw.split([',', '\n', '、']).map(str::trim).filter(|w| !w.is_empty()) {
            current = replace_case_insensitive(&current, word, "***");
        }
    }
    let max_chars = node.text_max_chars() as usize;
    if max_chars > 0 && current.chars().count() > max_chars {
        let keep = max_chars.saturating_sub(1);
        let mut truncated: String = current.chars().take(keep).collect();
        truncated.push('…');
        current = truncated;
    }
    if current.trim().is_empty() {
        UtilityOutcome::Dropped
    } else {
        UtilityOutcome::Immediate(vec![current])
    }
}

/// Single-pass placeholder substitution so substituted `{text}` is never re-expanded.
fn render_template(template: &str, text: &str, ctx: &UtilityContext, seq: u64) -> String {
    let mut out = String::with_capacity(template.len() + text.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let token = &after_open[..close];
        match token {
            "text" => out.push_str(text),
            "speaker" => out.push_str(&ctx.speaker),
            "time" => out.push_str(&ctx.time_hms),
            "seq" => out.push_str(&seq.to_string()),
            "lang" => out.push_str(&ctx.language),
            _ => {
                out.push('{');
                out.push_str(token);
                out.push('}');
            }
        }
        rest = &after_open[close + 1..];
    }
    out.push_str(rest);
    out
}

fn split_text_chunks(text: &str, max_chars: usize) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= max_chars {
        return vec![trimmed.to_owned()];
    }
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < chars.len() && chunks.len() < MAX_SPLIT_CHUNKS {
        while start < chars.len() && chars[start].is_whitespace() {
            start += 1;
        }
        if start >= chars.len() {
            break;
        }
        let end_limit = (start + max_chars).min(chars.len());
        if end_limit == chars.len() {
            let piece: String = chars[start..end_limit].iter().collect();
            let piece = piece.trim();
            if !piece.is_empty() {
                chunks.push(piece.to_owned());
            }
            break;
        }
        // Prefer sentence end within the second half of the window, then whitespace, then hard cut.
        let half = start + max_chars / 2;
        let sentence_cut = (half..end_limit)
            .rev()
            .find(|&i| matches!(chars[i], '。' | '！' | '？' | '.' | '!' | '?' | '\n'))
            .map(|i| i + 1);
        let space_cut = (half..end_limit)
            .rev()
            .find(|&i| chars[i].is_whitespace());
        let cut = sentence_cut.or(space_cut).unwrap_or(end_limit);
        let piece: String = chars[start..cut].iter().collect();
        let piece = piece.trim();
        if !piece.is_empty() {
            chunks.push(piece.to_owned());
        }
        start = cut;
    }
    chunks
}

fn evaluate_text_split(node: &GraphNode, text: &str) -> UtilityOutcome {
    let max_chars = node.split_max_chars() as usize;
    let interval_ms = node.split_interval_ms();
    let chunks = split_text_chunks(text, max_chars);
    if chunks.is_empty() {
        return UtilityOutcome::Dropped;
    }
    if chunks.len() == 1 || interval_ms == 0 {
        return UtilityOutcome::Immediate(chunks);
    }
    let delayed = chunks
        .into_iter()
        .enumerate()
        .map(|(idx, chunk)| ((idx as u64).saturating_mul(interval_ms), chunk))
        .collect();
    UtilityOutcome::Delayed(delayed)
}

fn evaluate_sleep(node: &GraphNode, text: &str) -> UtilityOutcome {
    let delay_ms = node.sleep_delay_ms();
    if delay_ms == 0 {
        UtilityOutcome::Immediate(vec![text.to_owned()])
    } else {
        UtilityOutcome::Delayed(vec![(delay_ms, text.to_owned())])
    }
}

fn evaluate_switch(node: &GraphNode, text: &str, ctx: &UtilityContext) -> bool {
    let pattern_raw = node.switch_pattern();
    let patterns: Vec<&str> = pattern_raw
        .split([',', '|', '、'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if patterns.is_empty() {
        return false;
    }
    let case_sensitive = node.text_case_sensitive();
    let haystack = match node.switch_match_by() {
        "language" => ctx.language.as_str(),
        "speaker" => ctx.speaker.as_str(),
        _ => text,
    };
    if case_sensitive {
        patterns.iter().any(|p| haystack.contains(p))
    } else {
        let hay_lower = haystack.to_lowercase();
        patterns.iter().any(|p| hay_lower.contains(&p.to_lowercase()))
    }
}

/// Offline script-based language detector for routing and templates (no external dependencies).
pub(crate) fn detect_language(text: &str) -> Option<&'static str> {
    let mut kana = 0usize;
    let mut han = 0usize;
    let mut hangul = 0usize;
    let mut cyrillic = 0usize;
    let mut arabic = 0usize;
    let mut greek = 0usize;
    let mut thai = 0usize;
    let mut latin = 0usize;
    for ch in text.chars() {
        match ch as u32 {
            0x3040..=0x309F | 0x30A0..=0x30FF | 0xFF66..=0xFF9F => kana += 1,
            0x4E00..=0x9FFF | 0x3400..=0x4DBF => han += 1,
            0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => hangul += 1,
            0x0400..=0x04FF => cyrillic += 1,
            0x0600..=0x06FF => arabic += 1,
            0x0370..=0x03FF => greek += 1,
            0x0E00..=0x0E7F => thai += 1,
            _ if ch.is_ascii_alphabetic() => latin += 1,
            _ => {}
        }
    }
    if kana > 0 {
        return Some("Japanese");
    }
    if hangul > 0 {
        return Some("Korean");
    }
    if han > 0 {
        return Some("Chinese");
    }
    if cyrillic > 0 {
        return Some("Russian");
    }
    if arabic > 0 {
        return Some("Arabic");
    }
    if greek > 0 {
        return Some("Greek");
    }
    if thai > 0 {
        return Some("Thai");
    }
    if latin > 0 {
        return Some("English");
    }
    None
}

fn pick_random_index(len: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    let mut buf = [0u8; 8];
    if getrandom::fill(&mut buf).is_ok() {
        (u64::from_le_bytes(buf) as usize) % len
    } else {
        0
    }
}

fn evaluate_random_choice(node: &GraphNode, text: &str) -> UtilityOutcome {
    let raw = node.random_candidates();
    let candidates: Vec<&str> = raw
        .split(['\n', '|'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if candidates.is_empty() {
        return UtilityOutcome::Immediate(vec![text.to_owned()]);
    }
    let idx = pick_random_index(candidates.len());
    UtilityOutcome::Immediate(vec![candidates[idx].to_owned()])
}

// ------------------------------------------------------------------------- graph chain resolution

fn source_node_kind(source: &str) -> Option<&'static str> {
    match source {
        "mic" => Some("core.mic"),
        "chat" => Some("core.chat"),
        "speaker" => Some("core.speaker"),
        "ocr" => Some("core.ocr"),
        _ => None,
    }
}

/// Topologically orders the subset `subset` of enabled utility nodes in `graph` along enabled edges.
/// Ties break by the node's position in `graph.nodes` for deterministic execution order.
fn topo_sort_utilities(graph: &FreeGraph, subset: &BTreeSet<String>) -> Vec<UtilityStep> {
    let order_index: HashMap<&str, usize> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    let utility_ids: BTreeSet<&str> = graph
        .nodes
        .iter()
        .filter(|n| subset.contains(&n.id) && is_text_utility_kind(&n.kind))
        .map(|n| n.id.as_str())
        .collect();
    if utility_ids.is_empty() {
        return Vec::new();
    }

    let mut indegree: HashMap<&str, usize> = utility_ids.iter().map(|&id| (id, 0)).collect();
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
    // Compute reachability within `subset` so indirect edges through non-utility nodes
    // (such as `core.glossary` or `core.plugin`) preserve ordering between utility nodes.
    for &u in &utility_ids {
        let mut seen = BTreeSet::new();
        let mut q = VecDeque::new();
        for e in &graph.edges {
            if e.is_enabled() && e.from[0] == u && subset.contains(&e.to[0]) && seen.insert(e.to[0].as_str()) {
                q.push_back(e.to[0].as_str());
            }
        }
        while let Some(cur) = q.pop_front() {
            if cur != u && utility_ids.contains(cur) {
                adj.entry(u).or_default().push(cur);
                *indegree.entry(cur).or_insert(0) += 1;
                continue;
            }
            for e in &graph.edges {
                if e.is_enabled() && e.from[0] == cur && subset.contains(&e.to[0]) && seen.insert(e.to[0].as_str()) {
                    q.push_back(e.to[0].as_str());
                }
            }
        }
    }

    let mut ready: BTreeSet<(usize, &str)> = indegree
        .iter()
        .filter(|&(_, &deg)| deg == 0)
        .map(|(&id, _)| (order_index[id], id))
        .collect();
    let mut ordered_ids = Vec::with_capacity(utility_ids.len());
    while let Some((_, id)) = ready.pop_first() {
        ordered_ids.push(id);
        if let Some(neighbors) = adj.get(id) {
            for &next in neighbors {
                if let Some(deg) = indegree.get_mut(next) {
                    *deg = deg.saturating_sub(1);
                    if *deg == 0 {
                        ready.insert((order_index[next], next));
                    }
                }
            }
        }
    }
    ordered_ids
        .into_iter()
        .filter_map(|id| {
            let node = graph.nodes.iter().find(|n| n.id == id)?.clone();
            let allowed_ports: BTreeSet<String> = if node.kind == SWITCH_KIND {
                graph
                    .edges
                    .iter()
                    .filter(|e| e.is_enabled() && e.from[0] == id && subset.contains(&e.to[0]))
                    .map(|e| e.from[1].clone())
                    .collect()
            } else {
                BTreeSet::new()
            };
            Some(UtilityStep { node, allowed_ports })
        })
        .collect()
}

fn nodes_between_filtered(
    graph: &FreeGraph,
    is_source: impl Fn(&GraphNode) -> bool,
    is_sink: impl Fn(&GraphNode) -> bool,
    allow_mid: impl Fn(&GraphNode) -> bool,
) -> BTreeSet<String> {
    let node_by_id = |id: &str| graph.nodes.iter().find(|n| n.id == id);
    let mut forward = BTreeSet::new();
    let mut fq = VecDeque::new();
    for n in &graph.nodes {
        if is_source(n) && graph.node_is_enabled_in_graph(&n.id) && forward.insert(n.id.clone()) {
            fq.push_back(n.id.clone());
        }
    }
    while let Some(cur) = fq.pop_front() {
        for e in &graph.edges {
            if !e.is_enabled() || e.from[0] != cur {
                continue;
            }
            let Some(next) = node_by_id(&e.to[0]) else { continue };
            if !graph.node_is_enabled_in_graph(&next.id) {
                continue;
            }
            if (is_sink(next) || allow_mid(next)) && forward.insert(next.id.clone()) && !is_sink(next) {
                fq.push_back(next.id.clone());
            }
        }
    }

    let mut backward = BTreeSet::new();
    let mut bq = VecDeque::new();
    for n in &graph.nodes {
        if is_sink(n) && graph.node_is_enabled_in_graph(&n.id) && forward.contains(&n.id) && backward.insert(n.id.clone()) {
            bq.push_back(n.id.clone());
        }
    }
    while let Some(cur) = bq.pop_front() {
        for e in &graph.edges {
            if !e.is_enabled() || e.to[0] != cur {
                continue;
            }
            let Some(prev) = node_by_id(&e.from[0]) else { continue };
            if forward.contains(&prev.id) && backward.insert(prev.id.clone()) && !is_source(prev) {
                bq.push_back(prev.id.clone());
            }
        }
    }
    forward.intersection(&backward).cloned().collect()
}

fn matches_source_node(node: &GraphNode, source: &str) -> bool {
    if let Some(plugin_id) = source.strip_prefix("plugin_input:") {
        node.id == plugin_id && node.kind == "core.plugin"
    } else if let Some(phrase_id) = source.strip_prefix("phrase_source:") {
        node.id == phrase_id && node.kind == PHRASE_SOURCE_KIND
    } else {
        source_node_kind(source).is_some_and(|kind| node.kind == kind)
    }
}

fn matches_sink_kind(node: &GraphNode, sink_kind: &str) -> bool {
    if sink_kind == runtimes::SPEECH {
        runtimes::is_speech(&node.kind)
    } else {
        node.kind == sink_kind
    }
}

impl FreeGraph {
    /// Returns true if the graph contains any built-in text utility node (`core.rate_limit`,
    /// `core.debounce`). Existing workflows without utility nodes take the fast path.
    pub fn has_text_utility_nodes(&self) -> bool {
        self.nodes.iter().any(|n| is_text_utility_kind(&n.kind))
    }

    /// Ordered enabled utility steps sitting between `source` and any enabled `core.translate`
    /// node reachable from `source`.
    pub(crate) fn pre_translate_utility_chain(&self, source: &str) -> Vec<UtilityStep> {
        if !self.has_text_utility_nodes() {
            return Vec::new();
        }
        let subset = nodes_between_filtered(
            self,
            |n| matches_source_node(n, source),
            |n| n.kind == "core.translate",
            |n| n.kind != "core.talk_ai" && n.kind != "core.translate",
        );
        topo_sort_utilities(self, &subset)
    }

    /// Ordered enabled utility steps feeding `sink_kind` (or `runtimes::SPEECH` for any TTS node)
    /// from `source`.
    ///
    /// - When `after_translate` is `true`, resolves utility nodes strictly downstream of a
    ///   `core.translate` node reachable from `source` and upstream of `sink_kind`.
    /// - When `after_translate` is `false`, resolves utility nodes on direct paths from `source`
    ///   to `sink_kind` that do not cross `core.translate`.
    pub(crate) fn sink_utility_chain(
        &self,
        source: &str,
        sink_kind: &str,
        after_translate: bool,
    ) -> Vec<UtilityStep> {
        if !self.has_text_utility_nodes() {
            return Vec::new();
        }
        if after_translate {
            let reachable_tx: BTreeSet<String> = self
                .nodes
                .iter()
                .filter(|n| {
                    n.kind == "core.translate"
                        && self.node_is_enabled_in_graph(&n.id)
                        && self.nodes.iter().any(|src| {
                            matches_source_node(src, source)
                                && self.has_enabled_path_in_graph(&src.id, &n.id)
                        })
                })
                .map(|n| n.id.clone())
                .collect();
            if reachable_tx.is_empty() {
                return Vec::new();
            }
            let subset = nodes_between_filtered(
                self,
                |n| reachable_tx.contains(&n.id),
                |n| matches_sink_kind(n, sink_kind),
                |n| n.kind != "core.talk_ai" && n.kind != "core.translate",
            );
            topo_sort_utilities(self, &subset)
        } else {
            let subset = nodes_between_filtered(
                self,
                |n| matches_source_node(n, source),
                |n| matches_sink_kind(n, sink_kind),
                |n| n.kind != "core.talk_ai" && n.kind != "core.translate",
            );
            topo_sort_utilities(self, &subset)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::messages::plan::node_values::NodeValue;
    use std::sync::mpsc;

    fn step(node: GraphNode) -> UtilityStep {
        UtilityStep { node, allowed_ports: BTreeSet::new() }
    }

    fn switch_step(node: GraphNode, port: &str) -> UtilityStep {
        UtilityStep { node, allowed_ports: BTreeSet::from([port.to_owned()]) }
    }

    fn rate_limit_node(id: &str, interval_ms: u64, overflow: &str) -> UtilityStep {
        let mut node = GraphNode {
            id: id.into(),
            kind: RATE_LIMIT_KIND.into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        };
        assert!(node.set_own(&NodeValue::RateLimitIntervalMs(interval_ms)));
        assert!(node.set_own(&NodeValue::RateLimitOverflow(overflow.into())));
        step(node)
    }

    fn debounce_node(id: &str, window_ms: u64, mode: &str) -> UtilityStep {
        let mut node = GraphNode {
            id: id.into(),
            kind: DEBOUNCE_KIND.into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        };
        assert!(node.set_own(&NodeValue::DebounceWindowMs(window_ms)));
        assert!(node.set_own(&NodeValue::DebounceMode(mode.into())));
        step(node)
    }

    #[test]
    fn rate_limit_drop_mode_allows_one_per_interval() {
        let clock = Arc::new(FakeUtilityClock::new(1000));
        let runtime = UtilityRuntime::default();
        runtime.set_clock(clock.clone());
        let chain = vec![rate_limit_node("rl.1", 1000, "drop")];
        let ctx = UtilityContext::default();

        let mut cache = runtime.begin_message_eval();
        assert_eq!(
            runtime.evaluate_chain(&chain, "first", &ctx, &mut cache),
            UtilityOutcome::Immediate(vec!["first".into()])
        );

        clock.advance(500);
        let mut cache = runtime.begin_message_eval();
        assert_eq!(
            runtime.evaluate_chain(&chain, "second", &ctx, &mut cache),
            UtilityOutcome::Dropped
        );

        clock.advance(499);
        let mut cache = runtime.begin_message_eval();
        assert_eq!(
            runtime.evaluate_chain(&chain, "still-too-early", &ctx, &mut cache),
            UtilityOutcome::Dropped
        );

        clock.advance(1);
        let mut cache = runtime.begin_message_eval();
        assert_eq!(
            runtime.evaluate_chain(&chain, "third", &ctx, &mut cache),
            UtilityOutcome::Immediate(vec!["third".into()])
        );
    }

    #[test]
    fn rate_limit_queue_mode_schedules_fifo_slots_and_caps_overflow() {
        let clock = Arc::new(FakeUtilityClock::new(0));
        let runtime = UtilityRuntime::default();
        runtime.set_clock(clock.clone());
        let chain = vec![rate_limit_node("rl.q", 500, "queue")];
        let ctx = UtilityContext::default();

        assert_eq!(
            runtime.evaluate_chain(&chain, "m0", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["m0".into()])
        );
        for i in 1..=MAX_QUEUED_PER_NODE {
            let msg = format!("m{i}");
            assert_eq!(
                runtime.evaluate_chain(&chain, &msg, &ctx, &mut runtime.begin_message_eval()),
                UtilityOutcome::Delayed(vec![(i * 500, msg)])
            );
        }
        // Beyond MAX_QUEUED_PER_NODE, excess messages are dropped rather than growing unboundedly.
        assert_eq!(
            runtime.evaluate_chain(&chain, "overflow", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Dropped
        );

        // Once time passes beyond the reserved horizon, immediate delivery resumes cleanly.
        clock.advance((MAX_QUEUED_PER_NODE + 2) * 500);
        assert_eq!(
            runtime.evaluate_chain(&chain, "fresh", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["fresh".into()])
        );
    }

    #[test]
    fn debounce_duplicate_mode_suppresses_same_text_but_passes_distinct() {
        let clock = Arc::new(FakeUtilityClock::new(10_000));
        let runtime = UtilityRuntime::default();
        runtime.set_clock(clock.clone());
        let chain = vec![debounce_node("db.1", 2000, "duplicate")];
        let ctx = UtilityContext::default();

        assert_eq!(
            runtime.evaluate_chain(&chain, "hello", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["hello".into()])
        );
        clock.advance(500);
        // Same text (even with surrounding whitespace) is suppressed within window.
        assert_eq!(
            runtime.evaluate_chain(&chain, " hello ", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Dropped
        );
        // Distinct text passes immediately.
        assert_eq!(
            runtime.evaluate_chain(&chain, "world", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["world".into()])
        );
        // After window elapses since "hello", it passes again.
        clock.advance(1500);
        assert_eq!(
            runtime.evaluate_chain(&chain, "hello", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["hello".into()])
        );
    }

    #[test]
    fn debounce_any_mode_acts_as_cooldown() {
        let clock = Arc::new(FakeUtilityClock::new(100));
        let runtime = UtilityRuntime::default();
        runtime.set_clock(clock.clone());
        let chain = vec![debounce_node("db.any", 1500, "any")];
        let ctx = UtilityContext::default();

        assert_eq!(
            runtime.evaluate_chain(&chain, "one", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["one".into()])
        );
        clock.advance(1000);
        assert_eq!(
            runtime.evaluate_chain(&chain, "different", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Dropped
        );
        clock.advance(500);
        assert_eq!(
            runtime.evaluate_chain(&chain, "after-window", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["after-window".into()])
        );
    }

    #[test]
    fn shared_upstream_node_evaluates_once_across_fanout_branches() {
        let clock = Arc::new(FakeUtilityClock::new(0));
        let runtime = UtilityRuntime::default();
        runtime.set_clock(clock);
        let chain = vec![debounce_node("db.shared", 2000, "any")];
        let ctx = UtilityContext::default();

        let mut cache = runtime.begin_message_eval();
        assert_eq!(
            runtime.evaluate_chain(&chain, "line", &ctx, &mut cache),
            UtilityOutcome::Immediate(vec!["line".into()])
        );
        // Second branch for the same message hits cache instead of tripping the cooldown.
        assert_eq!(
            runtime.evaluate_chain(&chain, "line", &ctx, &mut cache),
            UtilityOutcome::Immediate(vec!["line".into()])
        );
    }

    #[test]
    fn debounce_before_rate_limit_does_not_burn_rate_slot_on_duplicates() {
        let clock = Arc::new(FakeUtilityClock::new(0));
        let runtime = UtilityRuntime::default();
        runtime.set_clock(clock.clone());
        let chain = vec![
            debounce_node("db.1", 5000, "duplicate"),
            rate_limit_node("rl.1", 1000, "drop"),
        ];
        let ctx = UtilityContext::default();

        assert_eq!(
            runtime.evaluate_chain(&chain, "dup", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["dup".into()])
        );
        clock.advance(1000);
        // "dup" is dropped by debounce, so rl.1 does NOT advance its slot.
        assert_eq!(
            runtime.evaluate_chain(&chain, "dup", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Dropped
        );
        // Immediately after, a distinct message passes rl.1 because its slot was not burned.
        assert_eq!(
            runtime.evaluate_chain(&chain, "fresh", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["fresh".into()])
        );
    }

    #[test]
    fn text_replace_masks_replaces_and_truncates_safely() {
        let mut node = GraphNode {
            id: "rep.1".into(),
            kind: TEXT_REPLACE_KIND.into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        };
        assert!(node.set_own(&NodeValue::TextFind("VRChat".into())));
        assert!(node.set_own(&NodeValue::TextReplace("VRC".into())));
        assert!(node.set_own(&NodeValue::TextMaskWords("secret, 秘密".into())));
        assert!(node.set_own(&NodeValue::TextMaxChars(18)));

        let runtime = UtilityRuntime::default();
        let ctx = UtilityContext::default();
        assert_eq!(
            runtime.evaluate_chain(
                &[step(node)],
                "hello vrchat secret 秘密 world",
                &ctx,
                &mut runtime.begin_message_eval(),
            ),
            UtilityOutcome::Immediate(vec!["hello VRC *** ***…".into()])
        );
    }

    #[test]
    fn text_template_expands_placeholders_in_single_pass_with_sequence() {
        let mut node = GraphNode {
            id: "tpl.1".into(),
            kind: TEXT_TEMPLATE_KIND.into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        };
        assert!(node.set_own(&NodeValue::TextTemplate("[{time} #{seq} {speaker}/{lang}] {text}".into())));

        let runtime = UtilityRuntime::default();
        let ctx = UtilityContext {
            speaker: "Alice".into(),
            language: "Japanese".into(),
            time_hms: "12:34:56".into(),
        };
        // Input containing `{time}` must NOT be expanded again (single-pass safety).
        assert_eq!(
            runtime.evaluate_chain(&[step(node.clone())], "say {time}", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["[12:34:56 #1 Alice/Japanese] say {time}".into()])
        );
        assert_eq!(
            runtime.evaluate_chain(&[step(node)], "next", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["[12:34:56 #2 Alice/Japanese] next".into()])
        );
    }

    #[test]
    fn text_split_respects_sentence_boundaries_and_optional_interval() {
        let mut node = GraphNode {
            id: "sp.1".into(),
            kind: TEXT_SPLIT_KIND.into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        };
        assert!(node.set_own(&NodeValue::TextMaxChars(12)));
        assert!(node.set_own(&NodeValue::SplitIntervalMs(500)));

        let runtime = UtilityRuntime::default();
        let ctx = UtilityContext::default();
        let out = runtime.evaluate_chain(
            &[step(node)],
            "こんにちは。お元気ですか？今日はいい天気です。",
            &ctx,
            &mut runtime.begin_message_eval(),
        );
        match out {
            UtilityOutcome::Delayed(items) => {
                assert!(items.len() >= 2, "{items:?}");
                assert_eq!(items[0].0, 0);
                assert_eq!(items[1].0, 500);
                for (_, chunk) in &items {
                    assert!(chunk.chars().count() <= 12, "chunk too long: {chunk}");
                }
            }
            other => panic!("expected delayed split chunks, got {other:?}"),
        }
    }

    #[test]
    fn sleep_counter_toggle_gate_language_detect_switch_and_random_choice_work() {
        let runtime = UtilityRuntime::default();
        let ctx = UtilityContext::default();

        // Sleep returns Delayed without blocking.
        let mut sleep_node = GraphNode {
            id: "sl.1".into(),
            kind: SLEEP_KIND.into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        };
        assert!(sleep_node.set_own(&NodeValue::SleepDelayMs(750)));
        assert_eq!(
            runtime.evaluate_chain(&[step(sleep_node)], "wait", &ctx, &mut runtime.begin_message_eval()),
            UtilityOutcome::Delayed(vec![(750, "wait".into())])
        );

        // Counter passes every 3rd message.
        let mut counter_node = GraphNode {
            id: "cnt.1".into(),
            kind: COUNTER_KIND.into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        };
        assert!(counter_node.set_own(&NodeValue::CounterEvery(3)));
        let c = vec![step(counter_node)];
        assert_eq!(runtime.evaluate_chain(&c, "1", &ctx, &mut runtime.begin_message_eval()), UtilityOutcome::Dropped);
        assert_eq!(runtime.evaluate_chain(&c, "2", &ctx, &mut runtime.begin_message_eval()), UtilityOutcome::Dropped);
        assert_eq!(runtime.evaluate_chain(&c, "3", &ctx, &mut runtime.begin_message_eval()), UtilityOutcome::Immediate(vec!["3".into()]));

        // Toggle gate blocks when toggled closed and passes when reopened.
        let gate_node = GraphNode {
            id: "gt.1".into(),
            kind: TOGGLE_GATE_KIND.into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        };
        let g = vec![step(gate_node)];
        assert_eq!(runtime.evaluate_chain(&g, "open", &ctx, &mut runtime.begin_message_eval()), UtilityOutcome::Immediate(vec!["open".into()]));
        assert!(!runtime.toggle_gate("gt.1", true));
        assert_eq!(runtime.evaluate_chain(&g, "blocked", &ctx, &mut runtime.begin_message_eval()), UtilityOutcome::Dropped);
        assert!(runtime.toggle_gate("gt.1", true));
        assert_eq!(runtime.evaluate_chain(&g, "reopened", &ctx, &mut runtime.begin_message_eval()), UtilityOutcome::Immediate(vec!["reopened".into()]));

        // Language detect enriches context for downstream conditional switch.
        let lang_node = GraphNode {
            id: "ld.1".into(),
            kind: LANGUAGE_DETECT_KIND.into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        };
        let mut sw_node = GraphNode {
            id: "sw.1".into(),
            kind: SWITCH_KIND.into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        };
        assert!(sw_node.set_own(&NodeValue::SwitchMatchBy("language".into())));
        assert!(sw_node.set_own(&NodeValue::SwitchPattern("Japanese".into())));
        let match_branch = vec![step(lang_node.clone()), switch_step(sw_node.clone(), "match")];
        let else_branch = vec![step(lang_node), switch_step(sw_node, "else")];

        let mut cache = runtime.begin_message_eval();
        assert_eq!(runtime.evaluate_chain(&match_branch, "こんにちは", &ctx, &mut cache), UtilityOutcome::Immediate(vec!["こんにちは".into()]));
        assert_eq!(runtime.evaluate_chain(&else_branch, "こんにちは", &ctx, &mut cache), UtilityOutcome::Dropped);

        let mut cache2 = runtime.begin_message_eval();
        assert_eq!(runtime.evaluate_chain(&match_branch, "Hello world", &ctx, &mut cache2), UtilityOutcome::Dropped);
        assert_eq!(runtime.evaluate_chain(&else_branch, "Hello world", &ctx, &mut cache2), UtilityOutcome::Immediate(vec!["Hello world".into()]));

        // Random choice selects from configured candidates.
        let mut rnd_node = GraphNode {
            id: "rn.1".into(),
            kind: RANDOM_CHOICE_KIND.into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        };
        assert!(rnd_node.set_own(&NodeValue::RandomCandidates("alpha|beta|gamma".into())));
        let picked = runtime.evaluate_chain(&[step(rnd_node)], "trigger", &ctx, &mut runtime.begin_message_eval());
        match picked {
            UtilityOutcome::Immediate(v) => {
                assert_eq!(v.len(), 1);
                assert!(["alpha", "beta", "gamma"].contains(&v[0].as_str()), "{v:?}");
            }
            other => panic!("expected random choice, got {other:?}"),
        }
    }

    #[test]
    fn delay_scheduler_delivers_in_order_and_cancels_on_reset() {
        let runtime = UtilityRuntime::default();
        let generation = runtime.generation();
        let (tx, rx) = mpsc::channel();

        let tx2 = tx.clone();
        assert!(runtime.schedule(Duration::from_millis(25), generation, move || {
            let _ = tx2.send("second");
        }));
        let tx1 = tx.clone();
        assert!(runtime.schedule(Duration::from_millis(5), generation, move || {
            let _ = tx1.send("first");
        }));

        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "first");
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), "second");

        // Cancel before due time prevents delivery.
        let gen2 = runtime.generation();
        let (cancel_tx, cancel_rx) = mpsc::channel();
        assert!(runtime.schedule(Duration::from_secs(5), gen2, move || {
            let _ = cancel_tx.send("should-not-run");
        }));
        assert_eq!(runtime.pending_timers(), 1);
        runtime.reset();
        assert_eq!(runtime.pending_timers(), 0);
        // Scheduling with stale generation is rejected.
        assert!(!runtime.schedule(Duration::from_millis(1), gen2, move || {
            let _ = tx.send("stale");
        }));
        assert!(cancel_rx.try_recv().is_err());
    }
}
