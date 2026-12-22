//! The pipeline's behaviour with fake readers, capture, detector and clock: ported from
//! src-python/test/test_ocr_pipeline.py, test_ocr_reuse.py, test_ocr_failure_backoff.py
//! and test_ocr_runtime_results.py. Each test names the Python test it ports.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use astarot_error_codes::UiErrorCode;
use astarot_ocr_runtime::chatbox::ChatboxDetector;
use astarot_ocr_runtime::detection::{normalize_region, Candidate, RegionCandidates, RegionValue, Surface, FULL_REGION};
use astarot_ocr_runtime::engine::Word;
use astarot_ocr_runtime::failure::{Clock, Failure, Log};
use astarot_ocr_runtime::languages::OcrModelSpec;
use astarot_ocr_runtime::models::DETECTOR_FILE_NAME;
use astarot_ocr_runtime::pipeline::{
    crop_key, CaptureStatus, CaptureView, DedupCache, Detector, FrameSource, Message, OcrPipeline, PipelineCore, PipelineHandle, PipelineOptions, Reader, ReaderFactory, Reading, RecognitionCache, Settings,
    Shared, StartError, ENGINE_BACKOFF_THRESHOLD, RECOGNITION_REFRESH_SEC,
};
use astarot_ocr_runtime::text::{merge_words, similar, text_key};
use astarot_ocr_runtime::BgrImage;

// ---- fakes ---------------------------------------------------------------------------

#[derive(Default)]
struct FakeClock(Mutex<f64>);

impl FakeClock {
    fn set(&self, now: f64) {
        *self.0.lock().unwrap() = now;
    }
    fn advance(&self, seconds: f64) {
        *self.0.lock().unwrap() += seconds;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> f64 {
        *self.0.lock().unwrap()
    }
}

#[derive(Default)]
struct Logs {
    errors: Mutex<Vec<String>>,
    infos: Mutex<Vec<String>>,
}

impl Log for Logs {
    fn error(&self, message: &str) {
        self.errors.lock().unwrap().push(message.to_string());
    }
    fn info(&self, message: &str) {
        self.infos.lock().unwrap().push(message.to_string());
    }
}

impl Logs {
    fn errors(&self) -> usize {
        self.errors.lock().unwrap().len()
    }
    fn count(&self, word: &str) -> usize {
        self.infos.lock().unwrap().iter().filter(|m| m.contains(word)).count()
    }
    fn find(&self, word: &str) -> Vec<String> {
        self.infos.lock().unwrap().iter().filter(|m| m.contains(word)).cloned().collect()
    }
}

type ReadFn = Box<dyn FnMut(&BgrImage) -> Result<Vec<Word>, Failure> + Send>;

struct FakeReader {
    calls: AtomicUsize,
    behaviour: Mutex<ReadFn>,
}

impl FakeReader {
    fn returning(text: &str) -> Arc<FakeReader> {
        let words = words(&[text]);
        Arc::new(FakeReader { calls: AtomicUsize::new(0), behaviour: Mutex::new(Box::new(move |_| Ok(words.clone()))) })
    }
    fn set(&self, behaviour: ReadFn) {
        *self.behaviour.lock().unwrap() = behaviour;
    }
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl Reader for FakeReader {
    fn read(&self, crop: &BgrImage, _min_confidence: f64) -> Result<Vec<Word>, Failure> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        (self.behaviour.lock().unwrap())(crop)
    }
}

fn words(texts: &[&str]) -> Vec<Word> {
    texts.iter().map(|t| Word { text: t.to_string(), confidence: 0.9, bounds: None }).collect()
}

fn broken() -> Failure {
    Failure::new("RuntimeError", "broken_reader")
}

#[derive(Default)]
struct CaptureState {
    frame: Option<BgrImage>,
    backend: String,
    source: Option<Surface>,
    gets: usize,
    closes: usize,
    failure_active: bool,
    /// Backend to switch to while get() runs.
    switch_to: Option<String>,
    /// A stop flag get() sets, as a stop that arrives while the frame is captured.
    stop_on_get: Option<Arc<AtomicBool>>,
}

struct FakeCapture(Arc<Mutex<CaptureState>>);

impl FrameSource for FakeCapture {
    fn get(&mut self) -> Option<BgrImage> {
        let mut state = self.0.lock().unwrap();
        state.gets += 1;
        if let Some(backend) = state.switch_to.take() {
            state.backend = backend;
        }
        if let Some(stop) = &state.stop_on_get {
            stop.store(true, Ordering::SeqCst);
        }
        state.frame.clone()
    }
    fn backend(&self) -> String {
        self.0.lock().unwrap().backend.clone()
    }
    fn source(&self) -> Option<Surface> {
        self.0.lock().unwrap().source
    }
    fn failure_active(&self) -> bool {
        self.0.lock().unwrap().failure_active
    }
    fn close(&mut self) {
        self.0.lock().unwrap().closes += 1;
    }
}

#[derive(Default)]
struct DetectorState {
    candidates: Vec<Candidate>,
    calls: usize,
    settings: String,
    available: bool,
    load_failure: Option<Failure>,
    detect_failure: Option<Failure>,
    loads: usize,
    /// Runs while the model loads.
    on_load: Option<Box<dyn Fn() + Send>>,
}

struct FakeDetector(Arc<Mutex<DetectorState>>, &'static str);

impl Detector for FakeDetector {
    fn name(&self) -> String {
        self.1.to_string()
    }
    fn splits_bubbles(&self) -> bool {
        false
    }
    fn is_available(&self) -> bool {
        self.0.lock().unwrap().available
    }
    fn load_model(&mut self) -> Result<(), Failure> {
        let mut state = self.0.lock().unwrap();
        state.loads += 1;
        if let Some(on_load) = &state.on_load {
            on_load();
        }
        state.load_failure.clone().map_or(Ok(()), Err)
    }
    fn detect(&mut self, _frame: &BgrImage) -> Result<Vec<Candidate>, Failure> {
        let mut state = self.0.lock().unwrap();
        state.calls += 1;
        if let Some(failure) = state.detect_failure.clone() {
            return Err(failure);
        }
        Ok(state.candidates.clone())
    }
    fn settings(&self) -> String {
        self.0.lock().unwrap().settings.clone()
    }
}

/// A 64×24 crop filled with `value`.
fn filled(value: u8) -> BgrImage {
    BgrImage::filled(64, 24, value)
}

#[derive(Clone, Copy, PartialEq)]
enum Delivery {
    Accept,
    Reject,
    Fail,
}

struct Harness {
    clock: Arc<FakeClock>,
    logs: Arc<Logs>,
    received: Arc<Mutex<Vec<String>>>,
    readings: Arc<Mutex<Vec<Option<Reading>>>>,
    /// How long the message pipeline takes over each message.
    delivery_takes: Arc<Mutex<f64>>,
    delivery: Arc<Mutex<Delivery>>,
    callbacks: Arc<AtomicUsize>,
    reader: Arc<FakeReader>,
    capture: Arc<Mutex<CaptureState>>,
    detector: Arc<Mutex<DetectorState>>,
    opened: Arc<Mutex<Vec<String>>>,
    core: PipelineCore,
}

impl Harness {
    /// Python's TestRecognitionReuse.setUp: a detector returning one 64×24 crop, the
    /// chatbox filter off, a reader returning "hello world", the clock at 100.
    fn new() -> Harness {
        let clock = Arc::new(FakeClock::default());
        clock.set(100.0);
        let logs = Arc::new(Logs::default());
        let received = Arc::new(Mutex::new(Vec::new()));
        let readings = Arc::new(Mutex::new(Vec::new()));
        let delivery_takes = Arc::new(Mutex::new(0.0));
        let delivery = Arc::new(Mutex::new(Delivery::Accept));
        let callbacks = Arc::new(AtomicUsize::new(0));
        let callback = {
            let (received, delivery, callbacks) = (received.clone(), delivery.clone(), callbacks.clone());
            let (readings, takes, clock) = (readings.clone(), delivery_takes.clone(), clock.clone());
            Box::new(move |message: &Message| {
                callbacks.fetch_add(1, Ordering::SeqCst);
                readings.lock().unwrap().push(message.reading);
                clock.advance(*takes.lock().unwrap());
                match *delivery.lock().unwrap() {
                    Delivery::Accept => {
                        received.lock().unwrap().push(message.text.clone());
                        Ok(true)
                    }
                    Delivery::Reject => Ok(false),
                    Delivery::Fail => Err(Failure::new("RuntimeError", "callback_failed")),
                }
            })
        };
        let capture = Arc::new(Mutex::new(CaptureState { frame: Some(filled(20)), backend: "x11".into(), ..Default::default() }));
        let detector = Arc::new(Mutex::new(DetectorState { candidates: vec![((0, 0, 64, 24), filled(20))], available: true, settings: "0.7".into(), ..Default::default() }));
        let opened = Arc::new(Mutex::new(Vec::new()));
        let factory = {
            let (capture, opened) = (capture.clone(), opened.clone());
            Arc::new(move |title: &str| -> Box<dyn FrameSource> {
                opened.lock().unwrap().push(title.to_string());
                Box::new(FakeCapture(capture.clone()))
            })
        };
        let options = PipelineOptions { chatbox_filter: false, ..PipelineOptions::default() };
        let mut core = PipelineCore::new(options, callback, Some(Box::new(FakeDetector(detector.clone(), "fake"))), factory, clock.clone(), logs.clone());
        let reader = FakeReader::returning("hello world");
        core.set_reader(Some(reader.clone()));
        core.set_capture(Some(Box::new(FakeCapture(capture.clone()))));
        Harness { clock, logs, received, readings, delivery_takes, delivery, callbacks, reader, capture, detector, opened, core }
    }

    fn tick_now(&mut self) -> Result<(), Failure> {
        self.core.tick()
    }

    /// Advance the clock, then tick.
    fn tick(&mut self, seconds: f64) {
        self.clock.advance(seconds);
        self.core.tick().unwrap();
    }

    fn prime(&mut self) {
        self.core.tick().unwrap();
        self.tick(0.75);
        assert_eq!(self.reader.calls(), 1);
    }

    fn candidates(&self, candidates: Vec<Candidate>) {
        self.detector.lock().unwrap().candidates = candidates;
    }

    fn received(&self) -> Vec<String> {
        self.received.lock().unwrap().clone()
    }

    fn seen_at(&self) -> f64 {
        self.core.dedup.items[0].1
    }
}

// ---- recognition reuse (test_ocr_reuse.py) ---------------------------------------------

#[test]
fn identical_pixels_in_a_new_array_reuse_words_and_still_deduplicate() {
    let mut h = Harness::new();
    h.tick_now().unwrap();
    h.candidates(vec![((10, 0, 64, 24), filled(20))]);
    h.tick(0.75);
    assert_eq!(h.reader.calls(), 1);
    assert_eq!(h.received().len(), 1);
    assert_eq!((h.core.counts.ocr, h.core.counts.reused, h.core.counts.text, h.core.counts.bubble), (1, 1, 2, 2));
    assert_eq!(h.detector.lock().unwrap().calls, 2); // detection is never cached
}

#[test]
fn one_changed_pixel_reads_again() {
    let mut h = Harness::new();
    h.prime();
    let mut changed = filled(20);
    *changed.data.last_mut().unwrap() += 1;
    h.candidates(vec![((0, 0, 64, 24), changed)]);
    h.tick(0.75);
    assert_eq!(h.reader.calls(), 2);
}

#[test]
fn the_picture_shape_is_part_of_the_pixel_key() {
    // Python also keys on the dtype; Rust crops are always 8-bit BGR.
    let mut h = Harness::new();
    h.prime();
    let reshaped = BgrImage::new(32, 48, filled(20).data).unwrap();
    h.candidates(vec![((0, 0, 64, 24), reshaped)]);
    h.tick(0.75);
    assert_eq!(h.reader.calls(), 2);
}

#[test]
fn language_changes_invalidate_even_when_the_reader_and_model_are_shared() {
    let mut h = Harness::new();
    h.prime();
    for language in ["Japanese", "Korean", "auto"] {
        let reader: Arc<dyn Reader> = h.reader.clone();
        h.core.apply_pending(Settings { language_reader: Some((language.into(), reader)), ..Settings::default() });
        h.tick(0.75);
    }
    assert_eq!(h.reader.calls(), 4);
}

#[test]
fn reader_identity_change_reads_again() {
    let mut h = Harness::new();
    h.prime();
    let replacement = FakeReader::returning("hello world");
    h.core.set_reader(Some(replacement.clone()));
    h.tick(0.75);
    assert_eq!(replacement.calls(), 1);
    h.core.set_reader(Some(h.reader.clone()));
    h.tick(0.75);
    assert_eq!(h.reader.calls(), 2);
}

#[test]
fn model_root_changes_invalidate() {
    let mut h = Harness::new();
    h.prime();
    h.core.model_root = Some("another-model-root".into());
    h.tick(0.75);
    assert_eq!(h.reader.calls(), 2);
}

#[test]
fn scalar_and_region_settings_invalidate_even_with_identical_crops() {
    let mut h = Harness::new();
    h.prime();
    let changes: Vec<Settings> = vec![
        Settings { min_confidence: Some(0.99), ..Settings::default() },
        Settings { min_text_length: Some(50), ..Settings::default() },
        Settings { poll_interval_ms: Some(100), ..Settings::default() },
        Settings { chatbox_filter: Some(true), ..Settings::default() },
        Settings { region: Some(RegionValue::Values([0.1, 0.1, 0.8, 0.8])), ..Settings::default() },
    ];
    for settings in changes {
        let previous = h.reader.calls();
        h.core.apply_pending(settings);
        h.tick(0.75);
        assert_eq!(h.reader.calls(), previous + 1);
    }
}

#[test]
fn detector_replacement_and_reconfiguration_invalidate() {
    let mut h = Harness::new();
    h.prime();
    for _ in 0..3 {
        let detector: Box<dyn Detector> = Box::new(FakeDetector(h.detector.clone(), "fake"));
        h.core.apply_pending(Settings { detector: Some(Some(detector)), ..Settings::default() });
        h.tick(0.75);
    }
    assert_eq!(h.reader.calls(), 4);
}

#[test]
fn builtin_detector_setting_changes_are_not_reused() {
    let mut h = Harness::new();
    h.prime();
    for value in ["0.8", "padding 8", "nms 0.6", "size 320", "another.onnx"] {
        let previous = h.reader.calls();
        h.detector.lock().unwrap().settings = value.into();
        h.tick(0.75);
        assert_eq!(h.reader.calls(), previous + 1);
    }
}

#[test]
fn capture_title_and_capture_identity_changes_invalidate() {
    let mut h = Harness::new();
    h.prime();
    h.core.apply_pending(Settings { window_title: Some("Another VRChat".into()), ..Settings::default() });
    h.tick(0.75);
    h.core.set_capture(Some(Box::new(FakeCapture(h.capture.clone()))));
    h.tick(0.75);
    assert_eq!(h.reader.calls(), 3);
    assert_eq!(*h.opened.lock().unwrap(), vec!["Another VRChat".to_string()]);
}

#[test]
fn backend_change_during_get_invalidates_in_both_directions() {
    let mut h = Harness::new();
    h.prime();
    for backend in ["openvr_mirror", "x11"] {
        h.capture.lock().unwrap().switch_to = Some(backend.into());
        h.tick(0.75);
    }
    assert_eq!(h.reader.calls(), 3);
}

#[test]
fn missing_frame_discards_recognition_without_marking_text_seen() {
    let mut h = Harness::new();
    h.prime();
    let seen_at = h.seen_at();
    h.capture.lock().unwrap().frame = None;
    h.tick(0.75);
    assert_eq!(h.core.recognition.len(), 0);
    assert_eq!(h.seen_at(), seen_at);
    h.capture.lock().unwrap().frame = Some(filled(20));
    h.tick(0.75);
    assert_eq!(h.reader.calls(), 2);
}

#[test]
fn periodic_refresh_is_measured_from_read_not_last_hit() {
    let mut h = Harness::new();
    h.tick_now().unwrap();
    for _ in 1..20 {
        h.tick(1.0);
    }
    assert_eq!(h.reader.calls(), 1);
    let different = words(&["a different message"]);
    h.reader.set(Box::new(move |_| Ok(different.clone())));
    h.tick(1.0);
    assert_eq!(h.reader.calls(), 2);
    assert_eq!(h.received(), vec!["hello world", "a different message"]);
}

#[test]
fn empty_success_is_cached_but_also_refreshed() {
    let mut h = Harness::new();
    h.reader.set(Box::new(|_| Ok(Vec::new())));
    h.prime();
    assert!(h.received().is_empty());
    assert_eq!(h.core.counts.text, 0);
    h.tick(20.0);
    assert_eq!(h.reader.calls(), 2);
}

#[test]
fn reuse_refreshes_seen_for_longer_than_retention() {
    let mut h = Harness::new();
    for second in 0..91 {
        h.clock.set(100.0 + second as f64);
        h.tick_now().unwrap();
    }
    assert_eq!(h.received().len(), 1);
    assert_eq!(h.reader.calls(), 5);
    assert_eq!(h.seen_at(), 190.0);
}

#[test]
fn disappearance_and_reappearance_match_uncached_delivery() {
    let mut deliveries = Vec::new();
    for reuse in [false, true] {
        let mut h = Harness::new();
        let original: Candidate = ((0, 0, 64, 24), filled(20));
        let other: Candidate = ((0, 0, 64, 24), filled(40));
        let (first, second) = (words(&["hello world"]), words(&["a different message"]));
        h.reader.set(Box::new(move |crop| Ok(if crop.data[0] == 20 { first.clone() } else { second.clone() })));
        for second in 0..102 {
            h.clock.set(100.0 + second as f64);
            // Last seen at 39; back at 69 (exactly 30 s) and at 100 (over 30 s).
            h.candidates(vec![if second < 40 || second == 69 || second == 100 { original.clone() } else { other.clone() }]);
            if !reuse {
                h.core.reset_recognition();
            }
            h.tick_now().unwrap();
        }
        deliveries.push(h.received());
    }
    assert_eq!(deliveries[0], vec!["hello world", "a different message", "hello world"]);
    assert_eq!(deliveries[1], deliveries[0]);
}

#[test]
fn no_candidate_gap_expires_delivery_after_thirty_seconds() {
    let mut h = Harness::new();
    h.prime();
    h.candidates(Vec::new());
    for _ in 0..40 {
        h.tick(1.0);
    }
    h.candidates(vec![((0, 0, 64, 24), filled(20))]);
    h.tick(0.75);
    assert_eq!(h.received().len(), 2);
}

#[test]
fn no_frame_gap_also_expires_delivery() {
    let mut h = Harness::new();
    h.prime();
    h.capture.lock().unwrap().frame = None;
    for _ in 0..40 {
        h.tick(1.0);
    }
    assert!(h.core.dedup.is_empty());
    h.capture.lock().unwrap().frame = Some(filled(20));
    h.tick(0.75);
    assert_eq!(h.received().len(), 2);
}

#[test]
fn changing_slow_first_crop_does_not_starve_the_second() {
    let mut h = Harness::new();
    let attempted = Arc::new(Mutex::new(Vec::new()));
    {
        let (attempted, clock) = (attempted.clone(), h.clock.clone());
        h.reader.set(Box::new(move |crop| {
            attempted.lock().unwrap().push(crop.data[0]);
            clock.advance(0.7); // more than the 0.6 s budget
            let text = if crop.data[0] == 99 { "second bubble is readable" } else { "first bubble keeps changing" };
            Ok(words(&[text]))
        }));
    }
    for tick in 0..12u8 {
        h.candidates(vec![((0, 0, 64, 24), filled(tick)), ((80, 0, 64, 24), filled(99))]);
        h.tick(0.75);
    }
    let attempted = attempted.lock().unwrap();
    assert!(attempted[..2].contains(&99));
    assert!(h.received().iter().any(|t| t == "second bubble is readable"));
    assert!(attempted.len() <= 12);
}

#[test]
fn activation_gates_first_tick_and_rejected_delivery_is_retried() {
    let mut h = Harness::new();
    let active = Arc::new(AtomicBool::new(false));
    {
        let active = active.clone();
        h.core.set_activation_ready(Box::new(move || active.load(Ordering::SeqCst)));
    }
    h.tick_now().unwrap();
    assert_eq!(h.reader.calls(), 0);
    assert!(h.core.dedup.is_empty());
    active.store(true, Ordering::SeqCst);
    *h.delivery.lock().unwrap() = Delivery::Reject;
    h.tick(0.75);
    assert!(h.core.dedup.is_empty());
    assert_eq!(h.core.counts.emit, 0);
    *h.delivery.lock().unwrap() = Delivery::Accept;
    h.tick(0.75);
    h.tick(0.75);
    assert_eq!(h.received().len(), 1);
    assert_eq!(h.reader.calls(), 1); // reuse still applies
}

#[test]
fn confidence_reordering_and_small_motion_do_not_starve_a_bubble() {
    let mut h = Harness::new();
    let attempted = Arc::new(Mutex::new(Vec::new()));
    {
        let (attempted, clock) = (attempted.clone(), h.clock.clone());
        h.reader.set(Box::new(move |crop| {
            attempted.lock().unwrap().push(crop.data[0]);
            clock.advance(0.7);
            Ok(words(&["hello world"]))
        }));
    }
    for tick in 0..12i64 {
        let mut candidates = vec![((tick, 0, 64, 24), filled(tick as u8)), ((80 + tick, 0, 64, 24), filled(99))];
        if tick % 2 == 1 {
            candidates.reverse();
        }
        h.candidates(candidates);
        h.tick(0.75);
    }
    let attempted = attempted.lock().unwrap();
    assert!(attempted[..2].contains(&99));
    assert!(attempted.len() <= 12);
}

#[test]
fn slow_rotation_keeps_visible_messages_but_expires_absent_text() {
    let mut h = Harness::new();
    let texts = ["alpha message", "bravo reply", "charlie talks", "delta speaks", "echo greeting", "foxtrot says goodbye"];
    let crops: Vec<Candidate> = (0..6).map(|i| ((i * 80, 0, 64, 24), filled(i as u8))).collect();
    h.candidates(crops.clone());
    {
        let clock = h.clock.clone();
        h.reader.set(Box::new(move |crop| {
            clock.advance(6.0); // a full rotation takes over 30 seconds
            Ok(words(&[texts[crop.data[0] as usize]]))
        }));
    }
    for _ in 0..18 {
        h.tick(0.75);
    }
    assert_eq!(h.received(), texts);
    // New pixels at the same box must not keep the old text alive.
    h.candidates(vec![((0, 0, 64, 24), filled(1))]);
    for _ in 0..40 {
        h.tick(1.0);
    }
    assert!(!h.core.dedup.items.iter().any(|item| item.0 == text_key(texts[0])));
    h.candidates(crops[..1].to_vec());
    h.tick(0.75);
    let mut expected: Vec<&str> = texts.to_vec();
    expected.push(texts[0]);
    assert_eq!(h.received(), expected);
}

#[test]
fn distinct_short_replies_are_delivered_and_exact_repeats_are_not() {
    let mut h = Harness::new();
    for (index, text) in ["はい", "いや", "はい", "いや"].into_iter().enumerate() {
        h.candidates(vec![((0, 0, 64, 24), filled(index as u8))]);
        let reply = words(&[text]);
        h.reader.set(Box::new(move |_| Ok(reply.clone())));
        h.tick(0.75);
    }
    assert_eq!(h.received(), vec!["はい", "いや"]);
}

#[test]
fn callback_exception_does_not_mark_a_delivery() {
    let mut h = Harness::new();
    *h.delivery.lock().unwrap() = Delivery::Fail;
    let error = h.tick_now().unwrap_err();
    assert_eq!(error.cause().reason(), "callback_failed");
    assert!(h.core.dedup.is_empty());
    *h.delivery.lock().unwrap() = Delivery::Accept;
    h.tick(0.75);
    assert_eq!(h.received().len(), 1);
}

#[test]
fn deferred_candidate_must_still_be_present_in_current_frame() {
    let mut h = Harness::new();
    {
        let clock = h.clock.clone();
        h.reader.set(Box::new(move |_| {
            clock.advance(0.7);
            Ok(words(&["hello world"]))
        }));
    }
    h.candidates(vec![((0, 0, 64, 24), filled(20)), ((80, 0, 64, 24), filled(99))]);
    h.tick_now().unwrap();
    h.candidates(vec![((0, 0, 64, 24), filled(20))]);
    h.tick(0.75);
    assert_eq!(h.reader.calls(), 1); // only the current, cached first crop
    assert_eq!(h.received().len(), 1);
}

#[test]
fn cached_near_duplicate_refreshes_the_original_seen_timestamp() {
    let mut h = Harness::new();
    h.tick_now().unwrap();
    h.candidates(vec![((0, 0, 64, 24), filled(21))]);
    let jittered = words(&["hallo world"]);
    h.reader.set(Box::new(move |_| Ok(jittered.clone())));
    for _ in 0..40 {
        h.tick(1.0);
    }
    assert_eq!(h.received().len(), 1);
    assert_eq!(h.core.dedup.len(), 1);
    assert_eq!((h.core.dedup.items[0].1, h.core.dedup.items[0].2.as_str()), (140.0, "hello world"));
}

#[test]
fn failure_drops_all_cached_successes_and_backoff_still_engages() {
    let mut h = Harness::new();
    h.prime();
    let cached: Candidate = ((0, 0, 64, 24), filled(20));
    h.candidates(vec![cached.clone(), ((0, 0, 64, 24), filled(40))]);
    h.reader.set(Box::new(|_| Err(broken())));
    h.tick(0.75); // the cached crop succeeds, the new one fails
    assert_eq!(h.core.engine_failure_count, 1);
    assert_eq!(h.core.recognition.len(), 0);
    h.candidates(vec![cached]);
    h.tick(0.75);
    h.tick(0.75);
    assert_eq!(h.reader.calls(), 4);
    assert_eq!(h.core.engine_failure_count, 3);
    assert_eq!(h.core.engine_backoff, 1.0);
    assert_eq!(h.logs.errors(), 1);
    assert_eq!(h.logs.count("recovered"), 0);
    let detections = h.detector.lock().unwrap().calls;
    h.tick(0.1);
    assert_eq!(h.reader.calls(), 4);
    assert_eq!(h.detector.lock().unwrap().calls, detections);
    h.clock.set(h.core.engine_retry_at);
    h.tick_now().unwrap();
    assert_eq!(h.reader.calls(), 5);
    assert_eq!(h.core.engine_backoff, 2.0);
    h.clock.set(h.core.engine_retry_at);
    let fine = words(&["hello world"]);
    h.reader.set(Box::new(move |_| Ok(fine.clone())));
    h.tick_now().unwrap();
    h.tick(0.75);
    assert_eq!(h.reader.calls(), 6);
    assert_eq!(h.core.engine_failure_count, 0);
    assert_eq!(h.logs.count("recovered"), 1);
}

#[test]
fn refresh_failure_never_falls_back_to_expired_words() {
    let mut h = Harness::new();
    h.prime();
    h.reader.set(Box::new(|_| Err(broken())));
    h.clock.set(120.0);
    h.tick_now().unwrap();
    assert_eq!(h.core.counts.text, 2);
    assert_eq!(h.core.recognition.len(), 0);
    h.tick(0.75);
    assert_eq!(h.reader.calls(), 3);
    assert_eq!(h.core.engine_failure_count, 2);
}

#[test]
fn lru_is_bounded_and_hits_protect_recent_entries() {
    let mut h = Harness::new();
    for i in 0..32u8 {
        h.candidates(vec![((0, 0, 64, 24), filled(i))]);
        h.tick_now().unwrap();
    }
    h.candidates(vec![((0, 0, 64, 24), filled(0))]);
    h.tick_now().unwrap(); // protect the oldest entry
    h.candidates(vec![((0, 0, 64, 24), filled(32))]);
    h.tick_now().unwrap();
    assert_eq!(h.core.recognition.len(), 32);
    h.candidates(vec![((0, 0, 64, 24), filled(0))]);
    h.tick_now().unwrap();
    assert_eq!(h.reader.calls(), 33);
    h.candidates(vec![((0, 0, 64, 24), filled(1))]);
    h.tick_now().unwrap(); // the evicted entry is read again
    assert_eq!(h.reader.calls(), 34);
    assert_eq!(h.core.recognition.len(), 32);
}

#[test]
fn status_distinguishes_engine_calls_from_reuse() {
    let mut h = Harness::new();
    h.prime();
    h.core.log_status(130.0);
    let status = h.logs.find("OCR status");
    assert!(status[0].contains("tick=2 frame=2 candidate=2 ocr=1 reused=1 text=2 bubble=2 emit=1"), "{status:?}");
    assert_eq!(h.core.counts, Default::default());
}

#[test]
fn static_scene_reader_calls_per_simulated_minute() {
    for (interval_ms, baseline) in [(750u64, 480), (100, 3600)] {
        for reuse in [false, true] {
            let mut h = Harness::new();
            h.core.apply_pending(Settings { poll_interval_ms: Some(interval_ms as i64), ..Settings::default() });
            h.candidates((0..6).map(|i| ((0, 0, 64, 24), filled(i))).collect());
            for tick in 0..60_000 / interval_ms {
                h.clock.set(100.0 + (tick * interval_ms) as f64 / 1000.0);
                if !reuse {
                    h.core.reset_recognition();
                }
                h.tick_now().unwrap();
            }
            assert_eq!(h.reader.calls(), if reuse { 18 } else { baseline }, "interval {interval_ms} ms, reuse {reuse}");
        }
    }
}

// ---- failures and backoff (test_ocr_failure_backoff.py) ---------------------------------

/// TestPipelineBackoff.setUp: a broken reader, six distinct 8×8 candidates.
fn backoff_harness() -> Harness {
    let mut h = Harness::new();
    h.reader.set(Box::new(|_| Err(broken())));
    h.capture.lock().unwrap().frame = Some(BgrImage::filled(8, 8, 0));
    h.candidates((0..6).map(|i| ((0, 0, 8, 8), BgrImage::filled(8, 8, i))).collect());
    h.core.chatbox_filter = false;
    h
}

fn fail_three_times(h: &mut Harness) {
    for _ in 0..3 {
        h.tick_now().unwrap();
        h.clock.advance(0.75);
    }
}

#[test]
fn simulated_minute_limits_work_and_preserves_status_summaries() {
    let mut h = backoff_harness();
    for tick in 0..80 {
        h.clock.set(100.0 + tick as f64 * 0.75);
        h.tick_now().unwrap();
    }
    assert_eq!(h.reader.calls(), 8);
    assert_eq!(h.logs.errors(), 1);
    assert_eq!(h.logs.count("suppressed"), 0);
    h.clock.set(160.0);
    h.tick_now().unwrap(); // the summary is due even during a cooldown
    assert_eq!(h.reader.calls(), 8);
    assert_eq!(h.logs.count("suppressed"), 1);
    assert!(h.logs.find("suppressed")[0].contains("suppressed 7 repeated failures"));
    assert_eq!(h.logs.count("OCR status (30s)"), 2);
    assert_eq!(h.callbacks.load(Ordering::SeqCst), 0);
}

#[test]
fn backoff_skips_capture_detection_and_all_crops_and_is_capped() {
    let mut h = backoff_harness();
    fail_three_times(&mut h);
    assert_eq!(h.reader.calls(), 3); // one attempt per failed tick, not six
    for delay in [1.0, 2.0, 4.0, 8.0, 16.0, 30.0, 30.0] {
        let retry_at = h.core.engine_retry_at;
        assert_eq!(h.core.engine_backoff, delay);
        h.clock.set(retry_at - 0.001);
        let calls = (h.reader.calls(), h.capture.lock().unwrap().gets, h.detector.lock().unwrap().calls);
        h.tick_now().unwrap();
        assert_eq!(calls, (h.reader.calls(), h.capture.lock().unwrap().gets, h.detector.lock().unwrap().calls));
        h.clock.set(retry_at);
        h.tick_now().unwrap();
        assert_eq!(h.reader.calls(), calls.0 + 1);
    }
}

#[test]
fn empty_success_clears_backoff_and_recovery_is_logged_once() {
    let mut h = backoff_harness();
    fail_three_times(&mut h);
    h.clock.set(h.core.engine_retry_at);
    h.reader.set(Box::new(|_| Ok(Vec::new())));
    h.tick_now().unwrap();
    assert_eq!(h.core.engine_retry_at, 0.0);
    assert_eq!(h.core.engine_failure_count, 0);
    assert_eq!(h.reader.calls(), 9); // all six candidates resume at once
    h.tick_now().unwrap();
    assert_eq!(h.logs.count("recovered"), 1);
    h.reader.set(Box::new(|_| Err(broken())));
    h.clock.advance(RECOGNITION_REFRESH_SEC); // force a real health probe
    h.tick_now().unwrap();
    assert_eq!(h.logs.errors(), 2);
    assert_eq!(h.core.engine_backoff, 0.0);
}

#[test]
fn missing_frames_do_not_reset_an_engine_failure() {
    let mut h = backoff_harness();
    h.tick_now().unwrap();
    h.capture.lock().unwrap().frame = None;
    h.tick_now().unwrap();
    assert_eq!(h.core.engine_failure_count, 1);
    assert_eq!(h.logs.count("recovered"), 0);
}

#[test]
fn new_failure_kind_logs_again_without_evading_backoff() {
    let mut h = backoff_harness();
    let failures = Mutex::new(vec![Failure::new("ValueError", "two"), Failure::new("ValueError", "two"), Failure::new("RuntimeError", "one")]);
    h.reader.set(Box::new(move |_| Err(failures.lock().unwrap().pop().unwrap())));
    fail_three_times(&mut h);
    assert_eq!(h.logs.errors(), 2);
    assert_eq!(h.core.engine_backoff, 1.0);
    assert_eq!(ENGINE_BACKOFF_THRESHOLD, 3);
}

#[test]
fn a_different_reader_can_be_tried_without_waiting_for_old_cooldown() {
    let mut h = backoff_harness();
    fail_three_times(&mut h);
    let replacement = FakeReader::returning("");
    replacement.set(Box::new(|_| Ok(Vec::new())));
    h.core.apply_pending(Settings { language_reader: Some(("Korean".into(), replacement.clone())), ..Settings::default() });
    h.tick_now().unwrap();
    assert_eq!(replacement.calls(), 6);
    assert_eq!(h.core.engine_retry_at, 0.0);
}

#[test]
fn delivery_exceptions_use_tick_backoff_and_retry_until_accepted() {
    // Drives the worker loop itself with a fake clock (Python: the stop event's wait).
    let mut h = Harness::new();
    h.candidates(vec![((0, 0, 8, 8), BgrImage::filled(8, 8, 0))]);
    h.core.apply_pending(Settings { poll_interval_ms: Some(1000), ..Settings::default() });
    *h.delivery.lock().unwrap() = Delivery::Fail;
    let snapshots = Arc::new(Mutex::new(Vec::new()));
    let stop = h.core.stop_flag();
    let waiter = {
        let (clock, delivery, callbacks, snapshots) = (h.clock.clone(), h.delivery.clone(), h.callbacks.clone(), snapshots.clone());
        Box::new(move |seconds: f64| {
            snapshots.lock().unwrap().push((clock.now(), callbacks.load(Ordering::SeqCst)));
            clock.advance(seconds);
            if clock.now() >= 161.0 {
                *delivery.lock().unwrap() = Delivery::Accept;
            }
            if clock.now() >= 194.0 {
                stop.store(true, Ordering::SeqCst);
            }
        })
    };
    let shared = Shared::standalone(&h.core, Some(waiter));
    h.core.run(&shared);
    let snapshots = snapshots.lock().unwrap();
    let failures: Vec<_> = snapshots.iter().filter(|row| row.0 < 161.0).collect();
    assert_eq!(failures.last().unwrap().1, 6); // attempts at 100, 101, 103, 107, 115, 131
    assert_eq!(h.callbacks.load(Ordering::SeqCst), 7); // recovery at 161, then dedup
    assert_eq!(h.logs.errors(), 1);
    assert_eq!(h.logs.count("suppressed"), 1);
    assert_eq!(h.logs.count("recovered"), 1);
    assert_eq!(h.received().len(), 1);
    assert_eq!(h.capture.lock().unwrap().closes, 1);
}

#[test]
fn tick_failures_report_retrying_with_the_unknown_code() {
    let mut h = Harness::new();
    *h.delivery.lock().unwrap() = Delivery::Fail;
    let failure = h.tick_now().unwrap_err();
    h.core.stage_failure("tick", Some(&failure));
    let status = h.core.runtime_status();
    assert_eq!((status.state, status.stage, status.error_code.map(|code| code.as_str())), ("retrying", Some("tick"), Some("OCR_DISABLED_UNKNOWN")));
    assert!(h.core.dedup.is_empty());
}

// ---- stopping, activation and the reader within a tick -----------------------------------

#[test]
fn without_a_reader_nothing_is_captured() {
    let mut h = Harness::new();
    h.core.set_reader(None);
    h.tick_now().unwrap();
    assert_eq!(h.capture.lock().unwrap().gets, 0);
    assert_eq!(h.detector.lock().unwrap().calls, 0);
}

#[test]
fn a_stop_while_the_frame_is_captured_ends_the_tick_before_detection() {
    let mut h = Harness::new();
    h.capture.lock().unwrap().stop_on_get = Some(h.core.stop_flag());
    h.tick_now().unwrap();
    assert_eq!(h.capture.lock().unwrap().gets, 1);
    assert_eq!(h.detector.lock().unwrap().calls, 0);
    assert_eq!(h.reader.calls(), 0);
    assert_eq!(h.core.runtime_status().state, "stopped");
}

#[test]
fn a_stop_while_reading_delivers_nothing_and_leaves_the_other_crops_unread() {
    let mut h = Harness::new();
    h.candidates(vec![((0, 0, 64, 24), filled(20)), ((80, 0, 64, 24), filled(99))]);
    let stop = h.core.stop_flag();
    h.reader.set(Box::new(move |_| {
        stop.store(true, Ordering::SeqCst);
        Ok(words(&["hello world"]))
    }));
    h.tick_now().unwrap();
    assert_eq!(h.reader.calls(), 1);
    assert_eq!(h.callbacks.load(Ordering::SeqCst), 0);
    assert!(h.core.dedup.is_empty());
}

#[test]
fn activation_lost_during_a_tick_holds_the_message_back_until_it_returns() {
    let mut h = Harness::new();
    // Ready when the tick starts, not when its message would be delivered, then ready again.
    let answers = Arc::new(Mutex::new(vec![false, true]));
    {
        let answers = answers.clone();
        h.core.set_activation_ready(Box::new(move || answers.lock().unwrap().pop().unwrap_or(true)));
    }
    h.tick_now().unwrap();
    assert_eq!(h.reader.calls(), 1);
    assert_eq!(h.callbacks.load(Ordering::SeqCst), 0);
    assert!(h.core.dedup.is_empty());
    h.tick(0.75);
    assert_eq!(h.received(), vec!["hello world"]);
    assert_eq!(h.reader.calls(), 1); // the reading was kept
}

#[test]
fn settings_that_arrive_after_a_stop_are_dropped() {
    let mut h = Harness::new();
    h.core.stop_flag().store(true, Ordering::SeqCst);
    h.core.apply_pending(Settings { poll_interval_ms: Some(250), window_title: Some("VRChat (Other)".into()), ..Settings::default() });
    assert_eq!(h.core.poll_interval, 0.75);
    assert!(h.opened.lock().unwrap().is_empty());
}

#[test]
fn a_window_title_change_opens_a_capture_when_none_was_open() {
    let mut h = Harness::new();
    h.core.set_capture(None);
    h.core.apply_pending(Settings { window_title: Some("VRChat (Other)".into()), ..Settings::default() });
    assert_eq!(*h.opened.lock().unwrap(), vec!["VRChat (Other)".to_string()]);
    assert_eq!(h.capture.lock().unwrap().closes, 0);
    assert!(h.core.capture.is_some());
}

#[test]
fn a_detector_that_cannot_be_used_leaves_the_region_read() {
    let mut h = Harness::new();
    h.core.apply_pending(Settings { detector: Some(None), ..Settings::default() });
    assert_eq!(h.logs.count("candidates=region"), 1);
    let unavailable = Arc::new(Mutex::new(DetectorState::default()));
    h.core.apply_pending(Settings { detector: Some(Some(Box::new(FakeDetector(unavailable.clone(), "missing")))), ..Settings::default() });
    assert_eq!(h.core.detector_name(), "region");
    assert_eq!(unavailable.lock().unwrap().loads, 0);
    assert_eq!(h.logs.count("detector \"missing\" unavailable, reading the region instead"), 1);
    let broken = Arc::new(Mutex::new(DetectorState { available: true, load_failure: Some(Failure::new("RuntimeError", "bad_onnx")), ..Default::default() }));
    h.core.apply_pending(Settings { detector: Some(Some(Box::new(FakeDetector(broken.clone(), "broken")))), ..Settings::default() });
    assert_eq!(h.core.detector_name(), "region");
    assert_eq!(broken.lock().unwrap().loads, 1);
    assert_eq!(h.logs.errors(), 1);
    assert_eq!(h.logs.count("bubble detector model load failed, reading the region instead"), 1);
    // Staying on the region is no change: nothing more is logged, and reading goes on.
    assert_eq!(h.logs.count("candidates="), 1);
    h.tick_now().unwrap();
    assert_eq!(h.reader.calls(), 1);
}

#[test]
fn each_setting_of_the_chatbox_detector_is_part_of_the_reading_key() {
    let dir = std::env::temp_dir().join(format!("ocr-pipeline-test-{}-chatbox", std::process::id()));
    let mut detector = ChatboxDetector::new(dir.join(DETECTOR_FILE_NAME), 2).unwrap();
    assert_eq!(Detector::name(&detector), "vrct-vox-chatbox");
    assert!(!Detector::splits_bubbles(&detector)); // one bubble per detection
    let mut keys = HashSet::from([Detector::settings(&detector)]);
    detector.image_size = 640;
    keys.insert(Detector::settings(&detector));
    detector.confidence = 0.5;
    keys.insert(Detector::settings(&detector));
    detector.crop_padding = 8;
    keys.insert(Detector::settings(&detector));
    detector.nms_iou = 0.5;
    keys.insert(Detector::settings(&detector));
    detector.model_path = dir.join("another").join(DETECTOR_FILE_NAME);
    keys.insert(Detector::settings(&detector));
    assert_eq!(keys.len(), 6);
}

// ---- runtime results (test_ocr_runtime_results.py) ---------------------------------------

#[test]
fn detector_run_failure_backs_off_logs_once_and_recovers() {
    let mut h = Harness::new();
    h.detector.lock().unwrap().detect_failure = Some(Failure::new("OcrDetectorError", "broken_detector"));
    for _ in 0..3 {
        h.tick_now().unwrap();
        h.clock.set(h.core.detector_retry.retry_at);
    }
    assert_eq!(h.logs.errors(), 1);
    assert_eq!(h.reader.calls(), 0); // a failed detection never widens to the region
    let status = h.core.runtime_status();
    assert_eq!((status.state, status.stage, status.error_code.map(|code| code.as_str())), ("retrying", Some("detector"), Some("OCR_DISABLED_MODEL_LOAD_FAILED")));
    h.detector.lock().unwrap().detect_failure = None;
    h.tick_now().unwrap();
    assert_eq!(h.logs.count("recovered"), 1);
    assert_eq!(h.core.runtime_status().state, "reading");
}

#[test]
fn capture_failures_back_off_and_missing_frames_do_not_claim_recovery() {
    let mut h = Harness::new();
    {
        let mut capture = h.capture.lock().unwrap();
        capture.frame = None;
        capture.failure_active = true;
    }
    h.tick_now().unwrap();
    let status = h.core.runtime_status();
    assert_eq!((status.state, status.stage, status.error_code.map(|code| code.as_str())), ("retrying", Some("capture"), Some("OCR_DISABLED_CAPTURE_UNAVAILABLE")));
    let gets = h.capture.lock().unwrap().gets;
    h.tick(0.5); // inside the one-second cooldown
    assert_eq!(h.capture.lock().unwrap().gets, gets);
    h.capture.lock().unwrap().failure_active = false;
    h.clock.set(h.core.capture_retry.retry_at);
    h.tick_now().unwrap(); // still no frame: waiting, not ready, no recovery
    assert_eq!(h.core.runtime_status().state, "retrying");
    h.capture.lock().unwrap().frame = Some(filled(20));
    h.tick(0.75);
    assert_eq!(h.core.runtime_status().state, "reading");
}

#[test]
fn first_missing_frame_is_waiting_not_ready() {
    let mut h = Harness::new();
    h.capture.lock().unwrap().frame = None;
    h.tick_now().unwrap();
    let status = h.core.runtime_status();
    assert_eq!((status.state, status.stage), ("waiting", Some("capture")));
}

#[test]
fn replacing_a_failed_detector_clears_only_its_retry() {
    let mut h = Harness::new();
    h.detector.lock().unwrap().detect_failure = Some(Failure::new("OcrDetectorError", "broken"));
    h.tick_now().unwrap();
    assert!(h.core.detector_retry.retry_at > 0.0);
    h.core.engine_retry_at = 0.0;
    h.core.apply_pending(Settings { detector: Some(None), ..Settings::default() });
    assert_eq!(h.core.detector_retry.retry_at, 0.0);
    assert_eq!(h.core.detector_name(), "region");
    assert_eq!(h.core.runtime_status().stage, Some("capture"));
}

// ---- the region, without a detector ------------------------------------------------------

/// 64×24: `left` in the left 32 columns, `right` in the right 32.
fn halves(left: u8, right: u8) -> BgrImage {
    let mut picture = filled(left);
    for y in 0..24 {
        let row = y * 64 * 3;
        picture.data[row + 32 * 3..row + 64 * 3].fill(right);
    }
    picture
}

/// Each crop the reader is handed, as (width, height, first byte); it reads `words`.
fn crops_read(h: &Harness, words: Vec<Word>) -> Arc<Mutex<Vec<(usize, usize, u8)>>> {
    let crops = Arc::new(Mutex::new(Vec::new()));
    let seen = crops.clone();
    h.reader.set(Box::new(move |crop| {
        seen.lock().unwrap().push((crop.width, crop.height, crop.data[0]));
        Ok(words.clone())
    }));
    crops
}

#[test]
fn the_region_s_lines_are_regrouped_into_bubbles_and_each_is_delivered() {
    let mut h = Harness::new();
    h.core.set_detector(None);
    // Lines close together are one bubble; one far below is another.
    let crops = crops_read(&h, vec![line("first bubble", 0.0), line("second bubble", 40.0), line("goes on here", 47.0)]);
    h.tick_now().unwrap();
    assert_eq!(*crops.lock().unwrap(), vec![(64, 24, 20)]); // the whole window
    assert_eq!(h.received(), vec!["first bubble", "second bubble goes on here"]);
    assert_eq!(h.core.counts.bubble, 2);
    assert_eq!(h.detector.lock().unwrap().calls, 0);
    assert_eq!(h.core.runtime_status().detector.as_deref(), Some("region"));
}

#[test]
fn a_message_says_how_long_its_text_took_to_read_and_how_long_it_waited_for_the_one_before_it() {
    let mut h = Harness::new();
    h.core.set_detector(None);
    let clock = h.clock.clone();
    let lines = vec![line("first bubble", 0.0), line("second bubble", 40.0)];
    h.reader.set(Box::new(move |_| {
        clock.advance(0.25);
        Ok(lines.clone())
    }));
    *h.delivery_takes.lock().unwrap() = 0.5;
    h.tick_now().unwrap();
    assert_eq!(h.received(), vec!["first bubble", "second bubble"]);
    let readings = [Reading { took_ms: 250.0, waited_ms: 0.0 }, Reading { took_ms: 250.0, waited_ms: 500.0 }];
    assert_eq!(*h.readings.lock().unwrap(), readings.map(Some), "both were in one crop, read once");
}

#[test]
fn a_message_from_an_earlier_reading_does_not_say_how_long_it_took() {
    let mut h = Harness::new();
    *h.delivery.lock().unwrap() = Delivery::Reject;
    h.tick_now().unwrap();
    *h.delivery.lock().unwrap() = Delivery::Accept;
    h.tick(0.75);
    assert_eq!((h.reader.calls(), h.received()), (1, vec!["hello world".to_string()]));
    let readings = h.readings.lock().unwrap().clone();
    assert_eq!(readings.iter().map(Option::is_some).collect::<Vec<_>>(), [true, false]);
}

#[test]
fn with_the_chatbox_filter_on_only_the_region_s_chatboxes_are_delivered() {
    let mut h = Harness::new();
    h.core.set_detector(None);
    h.core.apply_pending(Settings { chatbox_filter: Some(true), ..Settings::default() });
    // 100×60: white glyphs on a dark panel in the top rows, an even grey sign further down.
    let mut frame = BgrImage::filled(100, 60, 128);
    for y in 0..10 {
        for x in 0..100 {
            let i = (y * 100 + x) * 3;
            frame.data[i..i + 3].fill(if x % 4 == 0 { 255 } else { 30 });
        }
    }
    h.capture.lock().unwrap().frame = Some(frame);
    let lines = vec![line("chat", 0.0), line("sign", 40.0)].into_iter().map(|mut word| {
        word.bounds = word.bounds.map(|(left, right, top, _)| (left, right, top, top + 10.0));
        word
    });
    let lines: Vec<Word> = lines.collect();
    h.reader.set(Box::new(move |_| Ok(lines.clone())));
    h.tick_now().unwrap();
    assert_eq!(h.received(), vec!["chat"]);
}

#[test]
fn each_view_reads_its_own_region_once_regions_are_set_per_view() {
    let mut h = Harness::new();
    h.core.set_detector(None);
    h.capture.lock().unwrap().frame = Some(halves(10, 200));
    let crops = crops_read(&h, words(&["hello world"]));
    // A single region is the desktop window's, and applies to the headset view as well.
    h.core.apply_pending(Settings { region: Some(RegionValue::Values([0.0, 0.0, 0.5, 1.0])), ..Settings::default() });
    h.capture.lock().unwrap().source = Some(Surface::Vr);
    h.tick_now().unwrap();
    let (window, vr) = (RegionValue::Values([0.0, 0.0, 0.5, 1.0]), RegionValue::Values([0.5, 0.0, 0.5, 1.0]));
    h.core.apply_pending(Settings { regions: Some((window, vr)), ..Settings::default() });
    assert_eq!(h.core.current_region(), (0.5, 0.0, 0.5, 1.0));
    h.tick(0.75);
    h.capture.lock().unwrap().source = Some(Surface::Window);
    assert_eq!(h.core.current_region(), (0.0, 0.0, 0.5, 1.0));
    h.tick(0.75);
    assert_eq!(*crops.lock().unwrap(), vec![(32, 24, 10), (32, 24, 200), (32, 24, 10)]);
}

#[test]
fn a_region_larger_than_the_reading_size_is_scaled_down_first() {
    let mut h = Harness::new();
    h.core.set_detector(None);
    h.core.region_source.max_side = 32;
    let crops = crops_read(&h, words(&["hello world"]));
    h.tick_now().unwrap();
    assert_eq!(*crops.lock().unwrap(), vec![(32, 12, 20)]);
}

#[test]
fn a_region_that_is_not_four_finite_numbers_reads_the_whole_view() {
    let mut h = Harness::new();
    h.core.set_detector(None);
    h.core.apply_pending(Settings { region: Some(RegionValue::Values([0.0, 0.0, 0.5, 1.0])), ..Settings::default() });
    h.core.apply_pending(Settings { region: Some(RegionValue::Invalid), ..Settings::default() });
    let crops = crops_read(&h, words(&["hello world"]));
    h.tick_now().unwrap();
    assert_eq!(*crops.lock().unwrap(), vec![(64, 24, 20)]);
    for value in [[f64::NAN, 0.0, 1.0, 1.0], [0.0, 0.0, f64::INFINITY, 0.5], [0.0, f64::NEG_INFINITY, 0.5, 0.5]] {
        assert_eq!(normalize_region(RegionValue::Values(value)), FULL_REGION, "{value:?}");
    }
    // A frame without pixels has no region to read.
    assert!(RegionCandidates::default().detect(&BgrImage::filled(0, 0, 0), None).is_empty());
}

// ---- settings, dedup and merging (test_ocr_pipeline.py) ------------------------------------

#[test]
fn init_values_are_clamped() {
    let make = |options: PipelineOptions| {
        PipelineCore::new(options, Box::new(|_| Ok(true)), None, Arc::new(|_: &str| -> Box<dyn FrameSource> { unreachable!() }), Arc::new(FakeClock::default()), Arc::new(Logs::default()))
    };
    assert_eq!(make(PipelineOptions { poll_interval_ms: 750, ..Default::default() }).poll_interval, 0.75);
    assert!(make(PipelineOptions { poll_interval_ms: 0, ..Default::default() }).poll_interval >= 0.1);
    assert_eq!(make(PipelineOptions { min_text_length: 0, ..Default::default() }).min_text_length, 1);
    assert_eq!(make(PipelineOptions { source_language: String::new(), ..Default::default() }).source_language, "auto");
    assert_eq!(make(PipelineOptions { window_title: String::new(), ..Default::default() }).window_title, "VRChat");
}

#[test]
fn retention_never_drops_below_twice_the_tick_interval() {
    let mut h = Harness::new();
    h.core.age_dedup(100.0);
    h.core.dedup.record(text_key("x"), "x", (0, 0), 40.0); // 63 s old by the next tick
    h.core.age_dedup(103.0); // 30 s > 2 × 3 s: the constant applies
    assert!(h.core.dedup.is_empty());
    h.core.dedup.record(text_key("y"), "y", (0, 0), 103.0);
    h.core.age_dedup(143.0); // a 40 s tick: retention rises to 80 s
    assert_eq!(h.core.dedup.len(), 1);
}

#[test]
fn scalar_settings_take_effect_and_pending_is_consumed_once() {
    let mut h = Harness::new();
    h.core.apply_pending(Settings { poll_interval_ms: Some(250), min_confidence: Some(0.3), min_text_length: Some(5), ..Settings::default() });
    assert_eq!(h.core.poll_interval, 0.25);
    assert!((h.core.tick_budget - 0.2).abs() < 1e-12);
    assert_eq!(h.core.min_confidence, 0.3);
    assert_eq!(h.core.min_text_length, 5);
    h.core.apply_pending(Settings { min_confidence: Some(f64::NAN), ..Settings::default() });
    assert_eq!(h.core.min_confidence, 0.3); // garbage is ignored
}

#[test]
fn language_change_swaps_the_reader_and_clears_the_dedup_cache() {
    let mut h = Harness::new();
    h.core.dedup.record("hash".into(), "こんにちは", (0, 0), 100.0);
    let korean = FakeReader::returning("x");
    h.core.apply_pending(Settings { language_reader: Some(("Korean".into(), korean.clone())), ..Settings::default() });
    assert_eq!(h.core.source_language, "Korean");
    assert!(Arc::ptr_eq(h.core.reader.as_ref().unwrap(), &(korean as Arc<dyn Reader>)));
    assert!(!h.core.dedup.seen("hash", "こんにちは", 101.0));
}

#[test]
fn window_title_change_reopens_the_capture_and_unchanged_values_touch_nothing() {
    let mut h = Harness::new();
    h.core.apply_pending(Settings { window_title: Some("VRChat".into()), ..Settings::default() });
    assert!(h.opened.lock().unwrap().is_empty());
    h.core.apply_pending(Settings { window_title: Some("VRChat (Other)".into()), ..Settings::default() });
    assert_eq!(h.capture.lock().unwrap().closes, 1);
    assert_eq!(*h.opened.lock().unwrap(), vec!["VRChat (Other)".to_string()]);
}

#[test]
fn dedup_cache_semantics() {
    let mut cache = DedupCache::default();
    assert!(!cache.seen("h1", "こんにちは", 100.0));
    cache.record("h1".into(), "こんにちは", (0, 0), 100.0);
    assert!(cache.seen("h1", "こんにちは", 100.5));
    assert!(cache.seen("h1", "こんにちは", 10_000.0)); // remembered no matter how long
    let mut cache = DedupCache::default();
    cache.record("h1".into(), "こんにちは", (0, 0), 100.0);
    for t in (101..200).step_by(5) {
        assert!(cache.seen("h1", "こんにちは", t as f64));
        cache.evict_stale(t as f64, 10.0);
    }
    assert!(cache.seen("h1", "こんにちは", 200.0));
    let mut cache = DedupCache::default();
    cache.record("h1".into(), "こんにちは", (0, 0), 100.0);
    cache.evict_stale(131.0, 30.0);
    assert!(!cache.seen("h1", "こんにちは", 131.0));
    let mut cache = DedupCache::default();
    cache.record("h1".into(), "hello world", (0, 0), 100.0);
    assert!(cache.seen("h2", "hallo world", 101.0));
    assert!(!cache.seen("h3", "ありがとうございます", 101.0));
    let mut cache = DedupCache::with_capacity(2);
    for (i, text) in ["aaaaaaaa", "bbbbbbbb", "cccccccc"].into_iter().enumerate() {
        cache.record(format!("h{i}"), text, (0, 0), 100.0 + i as f64);
    }
    cache.evict_stale(102.0, 30.0);
    assert!(!cache.seen("h0", "aaaaaaaa", 102.0));
    assert!(cache.seen("h2", "cccccccc", 102.0));
    // A key is remembered once: recording it again replaces its time, text and place.
    let mut cache = DedupCache::default();
    cache.record("h1".into(), "hello world", (0, 0), 100.0);
    cache.record("h1".into(), "hello world!", (5, 5), 101.0);
    assert_eq!(cache.items, vec![("h1".to_string(), 101.0, "hello world!".to_string(), (5, 5))]);
}

#[test]
fn reading_a_crop_again_replaces_its_words_and_their_read_time() {
    let mut cache = RecognitionCache::default();
    let key = crop_key(&filled(20));
    cache.record(key, words(&["old"]), 100.0);
    cache.record(key, words(&["new"]), 110.0);
    assert_eq!(cache.len(), 1);
    // Due twenty seconds after the newer read, not the older one.
    assert_eq!(cache.get(&key, 125.0), Some(words(&["new"])));
    assert_eq!(cache.get(&key, 130.0), None);
    assert!(cache.is_empty());
}

#[test]
fn similar_and_text_keys() {
    assert_eq!(text_key("Hello"), text_key("hELLO"));
    assert_ne!(text_key("hello"), text_key("world"));
    assert!(similar("hello world", "hello world", 2));
    assert!(similar("hello world", "hallo world", 2));
    assert!(similar("hello world", "hallo warld", 2));
    assert!(!similar("hello world", "hallo wxrlx", 2));
    assert!(!similar("hello world", "hello world!!!", 2));
    assert!(!similar("hello world", "hallo world", 0));
    assert!(similar("hello", "hallo", 2));
    assert!(!similar("hello", "halLo", 2));
    assert!(!similar("hello", "hello!!", 2));
    assert!(!similar("はい", "いや", 2)); // short texts must match exactly
}

fn line(text: &str, top: f64) -> Word {
    Word { text: text.into(), confidence: 0.9, bounds: Some((0.0, 100.0, top, top + 5.0)) }
}

#[test]
fn merging_lines_into_a_message() {
    assert_eq!(merge_words(&[line("窓の外に見える山が、夕焼けで少", 0.0), line("しずつ赤くなっている", 10.0)]), "窓の外に見える山が、夕焼けで少しずつ赤くなっている");
    assert_eq!(merge_words(&[line("La luce tra questi alberi sembra", 0.0), line("uscita da un sogno", 10.0)]), "La luce tra questi alberi sembra uscita da un sogno");
    assert_eq!(merge_words(&[line("1. Gather at the bridge.", 0.0), line("2. Take a group photo.", 10.0)]), "1. Gather at the bridge.\n2. Take a group photo.");
    assert_eq!(merge_words(&[line("行きましょう。", 0.0), line("そのあとで写真を撮ります", 10.0)]), "行きましょう。\nそのあとで写真を撮ります");
    assert_eq!(merge_words(&[line("しずつ", 20.0), line("窓の外に", 0.0)]), "窓の外にしずつ");
    assert_eq!(merge_words(&words(&["abc", "def"])), "abc def");
    assert_eq!(merge_words(&[line("  ", 0.0), line("hello", 10.0)]), "hello");
    assert_eq!(merge_words(&[]), "");
}

// ---- lifecycle (start errors, stop, restart) -----------------------------------------

struct Readers {
    result: Mutex<Result<Arc<dyn Reader>, astarot_ocr_runtime::Error>>,
    calls: AtomicUsize,
    /// Runs while the models load.
    on_load: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl ReaderFactory for Readers {
    fn reader_for(&self, _spec: &OcrModelSpec) -> Result<Arc<dyn Reader>, astarot_ocr_runtime::Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(on_load) = &*self.on_load.lock().unwrap() {
            on_load();
        }
        match &*self.result.lock().unwrap() {
            Ok(reader) => Ok(reader.clone()),
            Err(astarot_ocr_runtime::Error::ModelsMissing(ids)) => Err(astarot_ocr_runtime::Error::ModelsMissing(ids.clone())),
            Err(error) => Err(astarot_ocr_runtime::Error::Backend(error.to_string())),
        }
    }
}

fn pipeline(h: Harness, result: Result<Arc<dyn Reader>, astarot_ocr_runtime::Error>, probe: CaptureStatus) -> (OcrPipeline, Arc<Readers>) {
    let readers = Arc::new(Readers { result: Mutex::new(result), calls: AtomicUsize::new(0), on_load: Mutex::new(None) });
    (OcrPipeline::new(h.core, readers.clone(), Box::new(move |_| probe)), readers)
}

/// Waits up to five seconds for `done`.
fn eventually(done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

#[test]
fn start_reports_why_it_cannot_read() {
    let h = Harness::new();
    let (mut p, _) = pipeline(h, Err(astarot_ocr_runtime::Error::ModelsMissing(vec!["ppocrv6-small".into()])), CaptureStatus::Ok);
    assert_eq!(p.start(), Err(StartError::ModelMissing));
    assert!(!p.is_alive());

    let h = Harness::new();
    let (mut p, _) = pipeline(h, Err(astarot_ocr_runtime::Error::ModelsInvalid("hash mismatch".into())), CaptureStatus::Ok);
    assert_eq!(p.start(), Err(StartError::ModelLoadFailed));

    let h = Harness::new();
    h.detector.lock().unwrap().load_failure = Some(Failure::new("RuntimeError", "bad_onnx"));
    let reader: Arc<dyn Reader> = h.reader.clone();
    let (mut p, _) = pipeline(h, Ok(reader), CaptureStatus::Ok);
    assert_eq!(p.start(), Err(StartError::ModelLoadFailed));
    assert!(!p.is_alive());

    for (probe, error) in [(CaptureStatus::WindowNotFound, StartError::WindowNotFound), (CaptureStatus::CaptureUnavailable, StartError::CaptureUnavailable)] {
        let h = Harness::new();
        let reader: Arc<dyn Reader> = h.reader.clone();
        let (mut p, _) = pipeline(h, Ok(reader), probe);
        assert_eq!(p.start(), Err(error));
    }

    let mut h = Harness::new();
    h.core.source_language = "Klingon".into();
    let reader: Arc<dyn Reader> = h.reader.clone();
    let (mut p, _) = pipeline(h, Ok(reader), CaptureStatus::Ok);
    assert_eq!(p.start(), Err(StartError::UnsupportedLanguage));
    assert_eq!(StartError::UnsupportedLanguage.code().as_str(), "OCR_DISABLED_UNSUPPORTED_LANGUAGE");
}

#[test]
fn an_unavailable_detector_falls_back_to_the_region_at_start() {
    let h = Harness::new();
    h.detector.lock().unwrap().available = false;
    let reader: Arc<dyn Reader> = h.reader.clone();
    let (mut p, _) = pipeline(h, Ok(reader), CaptureStatus::Ok);
    assert_eq!(p.start(), Ok(true));
    assert!(p.stop());
    assert_eq!(p.core().unwrap().detector_name(), "region");
}

#[test]
fn start_runs_the_worker_and_stop_wakes_it_from_a_long_wait() {
    let mut h = Harness::new();
    h.core.apply_pending(Settings { poll_interval_ms: Some(30_000), ..Settings::default() });
    h.core.engine_retry_at = f64::INFINITY;
    let capture = h.capture.clone();
    let reader: Arc<dyn Reader> = h.reader.clone();
    let (mut p, readers) = pipeline(h, Ok(reader), CaptureStatus::Ok);
    assert_eq!(p.start(), Ok(true));
    assert_eq!(readers.calls.load(Ordering::SeqCst), 1);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(p.is_alive());
    let started = std::time::Instant::now();
    assert!(p.stop());
    assert!(started.elapsed() < std::time::Duration::from_secs(1), "stop must wake the worker, not wait out the interval");
    assert_eq!(p.runtime_status().state, "stopped");
    assert!(capture.lock().unwrap().closes >= 1);
    // A restart discards what was recognised and starts fresh.
    assert_eq!(p.core().unwrap().recognition.len(), 0);
    assert_eq!(p.core().unwrap().engine_retry_at, 0.0);
}

#[test]
fn settings_reach_the_idle_pipeline_and_language_failures_are_reported() {
    let h = Harness::new();
    let reader: Arc<dyn Reader> = h.reader.clone();
    let (mut p, readers) = pipeline(h, Ok(reader), CaptureStatus::Ok);
    assert_eq!(p.apply_config(Settings::default(), Some("Klingon".into())), Err(StartError::UnsupportedLanguage));
    assert_eq!(readers.calls.load(Ordering::SeqCst), 0);
    // Returning to the active language does not load anything.
    p.apply_config(Settings { poll_interval_ms: Some(250), ..Settings::default() }, Some("auto".into())).unwrap();
    assert_eq!(readers.calls.load(Ordering::SeqCst), 0);
    p.apply_pending_idle();
    assert_eq!(p.core().unwrap().poll_interval, 0.25);
    *readers.result.lock().unwrap() = Err(astarot_ocr_runtime::Error::ModelsMissing(vec!["ppocrv5-korean".into()]));
    assert_eq!(p.apply_config(Settings::default(), Some("Korean".into())), Err(StartError::ModelMissing));
    p.apply_pending_idle();
    assert_eq!(p.core().unwrap().source_language, "auto");
}

#[test]
fn every_reason_reading_cannot_start_has_a_code_of_its_own() {
    let reasons = [
        (StartError::EngineUnavailable, "OCR_DISABLED_ENGINE_UNAVAILABLE"),
        (StartError::ModelLoadFailed, "OCR_DISABLED_MODEL_LOAD_FAILED"),
        (StartError::UnsupportedLanguage, "OCR_DISABLED_UNSUPPORTED_LANGUAGE"),
        (StartError::ModelMissing, "OCR_DISABLED_MODEL_MISSING"),
        (StartError::WindowNotFound, "OCR_DISABLED_WINDOW_NOT_FOUND"),
        (StartError::CaptureUnavailable, "OCR_DISABLED_CAPTURE_UNAVAILABLE"),
        (StartError::Unknown, "OCR_DISABLED_UNKNOWN"),
    ];
    for (reason, code) in reasons {
        assert_eq!(reason.code().as_str(), code);
        assert_eq!(UiErrorCode::from(reason), reason.code());
        assert_eq!(reason.to_string(), code);
    }
    assert_eq!(reasons.iter().map(|(reason, _)| reason.code()).collect::<HashSet<_>>().len(), reasons.len());
}

#[test]
fn an_idle_pipeline_reports_its_core_and_a_handle_the_state_last_published() {
    let h = Harness::new();
    let reader: Arc<dyn Reader> = h.reader.clone();
    let (p, _) = pipeline(h, Ok(reader), CaptureStatus::Ok);
    let status = p.runtime_status();
    assert_eq!((status.state, status.stage, status.error_code, status.detector.as_deref()), ("waiting", Some("capture"), None, Some("fake")));
    let handle = p.handle();
    assert_eq!(handle.runtime_status(), status);
    assert!(!handle.is_alive());
    assert_eq!(handle.capture_view(), CaptureView::default());
}

#[test]
fn stopping_a_pipeline_that_never_started_keeps_its_core() {
    let h = Harness::new();
    let reader: Arc<dyn Reader> = h.reader.clone();
    let (mut p, _) = pipeline(h, Ok(reader), CaptureStatus::Ok);
    assert!(p.stop());
    assert!(p.core().unwrap().capture.is_none());
    assert_eq!(p.runtime_status().state, "stopped");
}

#[test]
fn before_the_first_start_the_active_language_loads_no_reader() {
    let mut h = Harness::new();
    h.core.set_reader(None);
    let reader: Arc<dyn Reader> = h.reader.clone();
    let (mut p, readers) = pipeline(h, Ok(reader), CaptureStatus::Ok);
    p.apply_config(Settings { poll_interval_ms: Some(250), ..Settings::default() }, Some("auto".into())).unwrap();
    p.apply_pending_idle();
    assert_eq!(readers.calls.load(Ordering::SeqCst), 0);
    let core = p.core().unwrap();
    assert_eq!((core.poll_interval, core.source_language.as_str()), (0.25, "auto"));
    assert!(core.reader.is_none()); // loaded when reading starts
}

#[test]
fn after_a_shutdown_nothing_starts_and_settings_are_ignored() {
    let h = Harness::new();
    let reader: Arc<dyn Reader> = h.reader.clone();
    let (mut p, readers) = pipeline(h, Ok(reader), CaptureStatus::Ok);
    p.request_shutdown();
    assert_eq!(p.start(), Ok(false));
    assert_eq!(readers.calls.load(Ordering::SeqCst), 0);
    assert!(!p.is_alive());
    assert_eq!(p.runtime_status().state, "stopped");
    assert_eq!(p.apply_config(Settings { poll_interval_ms: Some(250), ..Settings::default() }, Some("Korean".into())), Ok(()));
    assert_eq!(readers.calls.load(Ordering::SeqCst), 0);
    p.apply_pending_idle();
    assert_eq!(p.core().unwrap().poll_interval, 0.75);
}

#[test]
fn a_shutdown_while_the_start_loads_and_checks_cancels_it() {
    for phase in ["reader", "detector", "capture probe"] {
        let h = Harness::new();
        let handle: Arc<Mutex<Option<PipelineHandle>>> = Arc::default();
        let shut_down = {
            let handle = handle.clone();
            move || handle.lock().unwrap().as_ref().expect("the handle is set before the start").request_shutdown()
        };
        let probes = Arc::new(AtomicUsize::new(0));
        let probe: Box<dyn Fn(&str) -> CaptureStatus + Send> = {
            let probes = probes.clone();
            let shut_down = shut_down.clone();
            Box::new(move |_| {
                probes.fetch_add(1, Ordering::SeqCst);
                if phase == "capture probe" {
                    shut_down();
                }
                CaptureStatus::Ok
            })
        };
        if phase == "detector" {
            h.detector.lock().unwrap().on_load = Some(Box::new(shut_down.clone()));
        }
        let detector = h.detector.clone();
        let reader: Arc<dyn Reader> = h.reader.clone();
        let readers = Arc::new(Readers { result: Mutex::new(Ok(reader)), calls: AtomicUsize::new(0), on_load: Mutex::new(None) });
        if phase == "reader" {
            *readers.on_load.lock().unwrap() = Some(Box::new(shut_down));
        }
        let mut p = OcrPipeline::new(h.core, readers.clone(), probe);
        *handle.lock().unwrap() = Some(p.handle());
        assert_eq!(p.start(), Ok(false), "{phase}");
        assert!(!p.is_alive(), "{phase}");
        assert_eq!(p.runtime_status().state, "stopped", "{phase}");
        // Nothing after the step the shutdown arrived in (detector loads, capture probes), and
        // admission stays closed.
        let ran = [("reader", (0, 0)), ("detector", (1, 0)), ("capture probe", (1, 1))];
        let expected = ran.iter().find(|(name, _)| *name == phase).unwrap().1;
        assert_eq!((detector.lock().unwrap().loads, probes.load(Ordering::SeqCst)), expected, "{phase}");
        assert_eq!(p.start(), Ok(false), "{phase}");
        assert_eq!(readers.calls.load(Ordering::SeqCst), 1, "{phase}");
    }
}

#[test]
fn starting_a_running_pipeline_again_keeps_its_worker() {
    let mut h = Harness::new();
    h.core.apply_pending(Settings { poll_interval_ms: Some(30_000), ..Settings::default() });
    let reader: Arc<dyn Reader> = h.reader.clone();
    let (mut p, readers) = pipeline(h, Ok(reader), CaptureStatus::Ok);
    assert_eq!(p.start(), Ok(true));
    let handle = p.handle();
    assert!(handle.is_alive());
    // While it runs, the pipeline reports what the worker last published.
    assert!(eventually(|| p.runtime_status().state == "reading"), "{:?}", p.runtime_status());
    assert_eq!(p.start(), Ok(true));
    assert_eq!(readers.calls.load(Ordering::SeqCst), 1);
    assert!(p.stop());
    assert!(!handle.is_alive());
    assert_eq!(handle.runtime_status().state, "stopped");
}

#[test]
fn the_worker_opens_the_capture_for_its_window_when_none_is_open() {
    let mut h = Harness::new();
    h.core.set_capture(None);
    h.core.apply_pending(Settings { poll_interval_ms: Some(30_000), ..Settings::default() });
    let opened = h.opened.clone();
    let reader: Arc<dyn Reader> = h.reader.clone();
    let (mut p, _) = pipeline(h, Ok(reader), CaptureStatus::Ok);
    assert_eq!(p.start(), Ok(true));
    assert!(eventually(|| !opened.lock().unwrap().is_empty()), "the worker did not open a capture");
    assert!(p.stop());
    assert_eq!(*opened.lock().unwrap(), vec!["VRChat".to_string()]);
}

#[test]
fn a_running_worker_takes_a_language_change_on_its_next_tick() {
    let mut h = Harness::new();
    h.core.apply_pending(Settings { poll_interval_ms: Some(100), ..Settings::default() });
    let reader: Arc<dyn Reader> = h.reader.clone();
    let (mut p, readers) = pipeline(h, Ok(reader), CaptureStatus::Ok);
    assert_eq!(p.start(), Ok(true));
    let korean = FakeReader::returning("안녕하세요");
    *readers.result.lock().unwrap() = Ok(korean.clone());
    p.apply_config(Settings::default(), Some("Korean".into())).unwrap();
    assert_eq!(readers.calls.load(Ordering::SeqCst), 2); // the start's, then Korean's
    assert!(eventually(|| korean.calls() > 0), "the worker did not switch readers");
    assert!(p.stop());
    assert_eq!(p.core().unwrap().source_language, "Korean");
}

#[test]
fn queued_settings_merge_and_the_newest_value_wins() {
    let h = Harness::new();
    let reader: Arc<dyn Reader> = h.reader.clone();
    let (mut p, _) = pipeline(h, Ok(reader), CaptureStatus::Ok);
    p.apply_config(Settings { poll_interval_ms: Some(250), ..Settings::default() }, None).unwrap();
    p.apply_config(Settings { min_confidence: Some(0.3), ..Settings::default() }, None).unwrap();
    p.apply_config(Settings { poll_interval_ms: Some(500), ..Settings::default() }, None).unwrap();
    p.apply_pending_idle();
    let core = p.core().unwrap();
    assert_eq!((core.poll_interval, core.min_confidence), (0.5, 0.3));
}

#[test]
fn a_language_whose_models_fail_to_load_is_refused_and_logged() {
    let h = Harness::new();
    let logs = h.logs.clone();
    let (mut p, _) = pipeline(h, Err(astarot_ocr_runtime::Error::ModelsInvalid("hash mismatch".into())), CaptureStatus::Ok);
    assert_eq!(p.apply_config(Settings::default(), Some("Korean".into())), Err(StartError::ModelLoadFailed));
    assert_eq!(logs.errors(), 1);
    p.apply_pending_idle();
    assert_eq!(p.core().unwrap().source_language, "auto");
}

#[test]
fn a_tick_that_overruns_the_interval_is_followed_at_once() {
    let mut h = Harness::new();
    {
        let clock = h.clock.clone();
        h.reader.set(Box::new(move |_| {
            clock.advance(2.0); // longer than the 0.75 s interval
            Ok(words(&["hello world"]))
        }));
    }
    let waits = Arc::new(Mutex::new(Vec::new()));
    let waiter = {
        let (clock, waits, stop) = (h.clock.clone(), waits.clone(), h.core.stop_flag());
        Box::new(move |seconds: f64| {
            waits.lock().unwrap().push((clock.now(), seconds));
            stop.store(true, Ordering::SeqCst);
        })
    };
    let shared = Shared::standalone(&h.core, Some(waiter));
    h.core.run(&shared);
    // The second tick ran at once and reused the reading; only then did the worker sleep.
    assert_eq!(*waits.lock().unwrap(), vec![(102.0, 0.75)]);
    assert_eq!((h.core.counts.tick, h.reader.calls()), (2, 1));
}

#[test]
fn a_worker_that_does_not_stop_in_time_is_kept_with_its_capture_until_it_does() {
    let h = Harness::new();
    let (entered, reading) = std::sync::mpsc::channel();
    let release = Arc::new((Mutex::new(false), Condvar::new()));
    {
        let release = release.clone();
        h.reader.set(Box::new(move |_| {
            entered.send(()).ok();
            let (released, wake) = &*release;
            drop(wake.wait_while(released.lock().unwrap(), |released| !*released).unwrap());
            Ok(words(&["hello world"]))
        }));
    }
    let (logs, capture) = (h.logs.clone(), h.capture.clone());
    let reader: Arc<dyn Reader> = h.reader.clone();
    let (mut p, _) = pipeline(h, Ok(reader), CaptureStatus::Ok);
    assert_eq!(p.start(), Ok(true));
    reading.recv_timeout(Duration::from_secs(5)).expect("the worker reads");
    assert!(!p.stop()); // gives up after five seconds
    assert!(p.is_alive());
    assert_eq!(logs.count("stop timed out; retaining worker and capture until exit"), 1);
    assert_eq!(capture.lock().unwrap().closes, 0);
    *release.0.lock().unwrap() = true;
    release.1.notify_all();
    assert!(p.stop());
    assert_eq!(capture.lock().unwrap().closes, 1);
    assert!(p.core().is_some());
    assert_eq!(logs.count("stop timed out"), 1);
}
