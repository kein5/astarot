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
    DEBOUNCE_KIND, FreeGraph, GraphNode, RATE_LIMIT_KIND, is_text_utility_kind,
};
use super::plan::runtimes;

/// Maximum pending queued messages allowed per rate-limit node before overflow drops.
pub const MAX_QUEUED_PER_NODE: u64 = 16;

/// Maximum distinct recent messages tracked per debounce node before pruning.
const MAX_DEBOUNCE_ENTRIES: usize = 128;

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

/// Per-message deduplication cache so a utility node shared by multiple downstream branches
/// (for example `ASR -> Debounce -> {Chatbox, Caption}`) evaluates once per message using a
/// single consistent message timestamp.
pub(crate) struct UtilityEvalCache {
    base_now_ms: u64,
    entries: HashMap<(String, String, u64), UtilityOutcome>,
}

impl UtilityEvalCache {
    pub(crate) fn new(base_now_ms: u64) -> Self {
        Self { base_now_ms, entries: HashMap::new() }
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

    /// Evaluates an ordered chain of utility nodes on `input`, deduplicating shared nodes through
    /// `cache`.
    pub(crate) fn evaluate_chain(
        &self,
        chain: &[GraphNode],
        input: &str,
        cache: &mut UtilityEvalCache,
    ) -> UtilityOutcome {
        if chain.is_empty() {
            return UtilityOutcome::Immediate(vec![input.to_owned()]);
        }
        let base_now = cache.base_now_ms;
        let mut current: Vec<(u64, String)> = vec![(0, input.to_owned())];
        for node in chain {
            let mut next = Vec::new();
            for (delay_so_far, text) in current {
                let effective_now = base_now.saturating_add(delay_so_far);
                let step = self.evaluate_node_cached(node, &text, delay_so_far, effective_now, cache);
                match step {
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
        cache: &mut UtilityEvalCache,
    ) -> UtilityOutcome {
        let key = (node.id.clone(), text.to_owned(), delay_so_far);
        if let Some(cached) = cache.entries.get(&key) {
            return cached.clone();
        }
        let outcome = self.evaluate_node(node, text, now_ms);
        cache.entries.insert(key, outcome.clone());
        outcome
    }

    fn evaluate_node(&self, node: &GraphNode, text: &str, now_ms: u64) -> UtilityOutcome {
        match node.kind.as_str() {
            RATE_LIMIT_KIND => self.evaluate_rate_limit(node, text, now_ms),
            DEBOUNCE_KIND => self.evaluate_debounce(node, text, now_ms),
            _ => UtilityOutcome::Immediate(vec![text.to_owned()]),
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
fn topo_sort_utilities(graph: &FreeGraph, subset: &BTreeSet<String>) -> Vec<GraphNode> {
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
        .filter_map(|id| graph.nodes.iter().find(|n| n.id == id).cloned())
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

    /// Ordered enabled utility nodes sitting between `source` and any enabled `core.translate`
    /// node reachable from `source`.
    pub(crate) fn pre_translate_utility_chain(&self, source: &str) -> Vec<GraphNode> {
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

    /// Ordered enabled utility nodes feeding `sink_kind` (or `runtimes::SPEECH` for any TTS node)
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
    ) -> Vec<GraphNode> {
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

    fn rate_limit_node(id: &str, interval_ms: u64, overflow: &str) -> GraphNode {
        let mut node = GraphNode {
            id: id.into(),
            kind: RATE_LIMIT_KIND.into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        };
        assert!(node.set_own(&NodeValue::RateLimitIntervalMs(interval_ms)));
        assert!(node.set_own(&NodeValue::RateLimitOverflow(overflow.into())));
        node
    }

    fn debounce_node(id: &str, window_ms: u64, mode: &str) -> GraphNode {
        let mut node = GraphNode {
            id: id.into(),
            kind: DEBOUNCE_KIND.into(),
            version: 1,
            xy: [0, 0],
            settings: BTreeMap::new(),
        };
        assert!(node.set_own(&NodeValue::DebounceWindowMs(window_ms)));
        assert!(node.set_own(&NodeValue::DebounceMode(mode.into())));
        node
    }

    #[test]
    fn rate_limit_drop_mode_allows_one_per_interval() {
        let clock = Arc::new(FakeUtilityClock::new(1000));
        let runtime = UtilityRuntime::default();
        runtime.set_clock(clock.clone());
        let chain = vec![rate_limit_node("rl.1", 1000, "drop")];

        let mut cache = runtime.begin_message_eval();
        assert_eq!(
            runtime.evaluate_chain(&chain, "first", &mut cache),
            UtilityOutcome::Immediate(vec!["first".into()])
        );

        clock.advance(500);
        let mut cache = runtime.begin_message_eval();
        assert_eq!(
            runtime.evaluate_chain(&chain, "second", &mut cache),
            UtilityOutcome::Dropped
        );

        clock.advance(499);
        let mut cache = runtime.begin_message_eval();
        assert_eq!(
            runtime.evaluate_chain(&chain, "still-too-early", &mut cache),
            UtilityOutcome::Dropped
        );

        clock.advance(1);
        let mut cache = runtime.begin_message_eval();
        assert_eq!(
            runtime.evaluate_chain(&chain, "third", &mut cache),
            UtilityOutcome::Immediate(vec!["third".into()])
        );
    }

    #[test]
    fn rate_limit_queue_mode_schedules_fifo_slots_and_caps_overflow() {
        let clock = Arc::new(FakeUtilityClock::new(0));
        let runtime = UtilityRuntime::default();
        runtime.set_clock(clock.clone());
        let chain = vec![rate_limit_node("rl.q", 500, "queue")];

        assert_eq!(
            runtime.evaluate_chain(&chain, "m0", &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["m0".into()])
        );
        for i in 1..=MAX_QUEUED_PER_NODE {
            let msg = format!("m{i}");
            assert_eq!(
                runtime.evaluate_chain(&chain, &msg, &mut runtime.begin_message_eval()),
                UtilityOutcome::Delayed(vec![(i * 500, msg)])
            );
        }
        // Beyond MAX_QUEUED_PER_NODE, excess messages are dropped rather than growing unboundedly.
        assert_eq!(
            runtime.evaluate_chain(&chain, "overflow", &mut runtime.begin_message_eval()),
            UtilityOutcome::Dropped
        );

        // Once time passes beyond the reserved horizon, immediate delivery resumes cleanly.
        clock.advance((MAX_QUEUED_PER_NODE + 2) * 500);
        assert_eq!(
            runtime.evaluate_chain(&chain, "fresh", &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["fresh".into()])
        );
    }

    #[test]
    fn debounce_duplicate_mode_suppresses_same_text_but_passes_distinct() {
        let clock = Arc::new(FakeUtilityClock::new(10_000));
        let runtime = UtilityRuntime::default();
        runtime.set_clock(clock.clone());
        let chain = vec![debounce_node("db.1", 2000, "duplicate")];

        assert_eq!(
            runtime.evaluate_chain(&chain, "hello", &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["hello".into()])
        );
        clock.advance(500);
        // Same text (even with surrounding whitespace) is suppressed within window.
        assert_eq!(
            runtime.evaluate_chain(&chain, " hello ", &mut runtime.begin_message_eval()),
            UtilityOutcome::Dropped
        );
        // Distinct text passes immediately.
        assert_eq!(
            runtime.evaluate_chain(&chain, "world", &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["world".into()])
        );
        // After window elapses since "hello", it passes again.
        clock.advance(1500);
        assert_eq!(
            runtime.evaluate_chain(&chain, "hello", &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["hello".into()])
        );
    }

    #[test]
    fn debounce_any_mode_acts_as_cooldown() {
        let clock = Arc::new(FakeUtilityClock::new(100));
        let runtime = UtilityRuntime::default();
        runtime.set_clock(clock.clone());
        let chain = vec![debounce_node("db.any", 1500, "any")];

        assert_eq!(
            runtime.evaluate_chain(&chain, "one", &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["one".into()])
        );
        clock.advance(1000);
        assert_eq!(
            runtime.evaluate_chain(&chain, "different", &mut runtime.begin_message_eval()),
            UtilityOutcome::Dropped
        );
        clock.advance(500);
        assert_eq!(
            runtime.evaluate_chain(&chain, "after-window", &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["after-window".into()])
        );
    }

    #[test]
    fn shared_upstream_node_evaluates_once_across_fanout_branches() {
        let clock = Arc::new(FakeUtilityClock::new(0));
        let runtime = UtilityRuntime::default();
        runtime.set_clock(clock);
        let chain = vec![debounce_node("db.shared", 2000, "any")];

        let mut cache = runtime.begin_message_eval();
        assert_eq!(
            runtime.evaluate_chain(&chain, "line", &mut cache),
            UtilityOutcome::Immediate(vec!["line".into()])
        );
        // Second branch for the same message hits cache instead of tripping the cooldown.
        assert_eq!(
            runtime.evaluate_chain(&chain, "line", &mut cache),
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

        assert_eq!(
            runtime.evaluate_chain(&chain, "dup", &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["dup".into()])
        );
        clock.advance(1000);
        // "dup" is dropped by debounce, so rl.1 does NOT advance its slot.
        assert_eq!(
            runtime.evaluate_chain(&chain, "dup", &mut runtime.begin_message_eval()),
            UtilityOutcome::Dropped
        );
        // Immediately after, a distinct message passes rl.1 because its slot was not burned.
        assert_eq!(
            runtime.evaluate_chain(&chain, "fresh", &mut runtime.begin_message_eval()),
            UtilityOutcome::Immediate(vec!["fresh".into()])
        );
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
