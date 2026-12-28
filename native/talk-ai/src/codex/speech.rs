//! Three-level priority speech queue and text sanitizer for Codex Talk AI (Issue #3038, ADR-043).
//!
//! Priority order is strictly `Urgent > Result > Progress`:
//! - `Urgent`: approvals, user input prompts, API key rejection, quota limits, disconnects,
//!   local status replies, and steer confirmations.
//! - `Result`: completed, interrupted, or failed task summaries.
//! - `Progress`: coalesced into a single pending slot so rapid updates never pile up.
//!
//! [`sanitize_for_speech`] ensures raw stack traces, stderr dumps, fenced code blocks, diff
//! hunks, and secret-like tokens are never spoken aloud.

use std::collections::VecDeque;

const MAX_URGENT_ITEMS: usize = 16;
const MAX_RESULT_ITEMS: usize = 8;
const MAX_SPOKEN_CHARS: usize = 320;

/// Speech priority level (ADR-043, Decision 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SpeechPriority {
    Progress = 0,
    Result = 1,
    Urgent = 2,
}

/// One sanitized utterance queued for TTS playback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeechItem {
    pub priority: SpeechPriority,
    pub text: String,
    pub tag: &'static str,
}

/// Result of enqueuing a speech item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnqueueOutcome {
    pub enqueued: bool,
    /// True when an urgent item should interrupt lower-priority progress currently playing.
    pub preempt_progress: bool,
}

/// Three-level priority speech queue with single-slot coalescing for `Progress` updates.
#[derive(Debug, Default)]
pub struct SpeechQueue {
    urgent: VecDeque<SpeechItem>,
    result: VecDeque<SpeechItem>,
    progress: Option<SpeechItem>,
}

impl SpeechQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sanitizes `text` and enqueues it at `priority`.
    ///
    /// Returns `enqueued: false` when nothing speakable remains after sanitization.
    pub fn push(&mut self, priority: SpeechPriority, tag: &'static str, text: &str) -> EnqueueOutcome {
        let Some(clean) = sanitize_for_speech(text) else {
            return EnqueueOutcome {
                enqueued: false,
                preempt_progress: false,
            };
        };
        let item = SpeechItem {
            priority,
            text: clean,
            tag,
        };
        match priority {
            SpeechPriority::Urgent => {
                if self.urgent.len() >= MAX_URGENT_ITEMS {
                    self.urgent.pop_front();
                }
                self.urgent.push_back(item);
                EnqueueOutcome {
                    enqueued: true,
                    preempt_progress: true,
                }
            }
            SpeechPriority::Result => {
                if self.result.len() >= MAX_RESULT_ITEMS {
                    self.result.pop_front();
                }
                self.result.push_back(item);
                EnqueueOutcome {
                    enqueued: true,
                    preempt_progress: false,
                }
            }
            SpeechPriority::Progress => {
                // Single coalescing slot: a newer progress update supersedes an unread older one.
                self.progress = Some(item);
                EnqueueOutcome {
                    enqueued: true,
                    preempt_progress: false,
                }
            }
        }
    }

    /// Pops the highest-priority item (`Urgent` > `Result` > `Progress`).
    pub fn pop(&mut self) -> Option<SpeechItem> {
        if let Some(item) = self.urgent.pop_front() {
            return Some(item);
        }
        if let Some(item) = self.result.pop_front() {
            return Some(item);
        }
        self.progress.take()
    }

    /// Drops all queued items across every priority level.
    pub fn clear(&mut self) {
        self.urgent.clear();
        self.result.clear();
        self.progress = None;
    }

    pub fn is_empty(&self) -> bool {
        self.urgent.is_empty() && self.result.is_empty() && self.progress.is_none()
    }

    pub fn len(&self) -> usize {
        self.urgent.len() + self.result.len() + usize::from(self.progress.is_some())
    }
}

/// Cleans text for spoken narration: strips fenced code blocks, stack traces, diff hunks, and
/// secret-like credentials, collapses whitespace, and caps spoken length.
pub fn sanitize_for_speech(raw: &str) -> Option<String> {
    if raw.trim().is_empty() {
        return None;
    }

    let mut in_fence = false;
    let mut in_pem = false;
    let mut kept_lines: Vec<String> = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        if trimmed.starts_with("-----BEGIN ") && trimmed.contains("KEY-----") {
            in_pem = true;
            continue;
        }
        if in_pem {
            if trimmed.starts_with("-----END ") {
                in_pem = false;
            }
            continue;
        }
        if trimmed.is_empty() || is_noise_line(trimmed) {
            continue;
        }
        let cleaned = strip_inline_markdown(&redact_secrets(trimmed));
        let cleaned = cleaned.trim();
        if !cleaned.is_empty() {
            kept_lines.push(cleaned.to_owned());
        }
    }

    if kept_lines.is_empty() {
        return None;
    }

    let joined = kept_lines.join(" ");
    let collapsed = collapse_whitespace(&joined);
    if collapsed.is_empty() {
        return None;
    }

    Some(truncate_for_speech(&collapsed, MAX_SPOKEN_CHARS))
}

fn is_noise_line(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("stack backtrace:")
        || lower.starts_with("traceback (most recent call last):")
        || lower.starts_with("note: run with `rust_backtrace")
        || lower.starts_with("caused by:")
        || lower.starts_with("thread '") && lower.contains("panicked at")
        || lower.starts_with("diff --git ")
        || trimmed.starts_with("@@ -")
        || trimmed.starts_with("+++ ")
        || trimmed.starts_with("--- ")
        || lower.starts_with("stderr:")
        || lower.starts_with("error[e")
    {
        return true;
    }
    // JavaScript / Java / .NET / Rust stack frame patterns.
    if (lower.starts_with("at ") && trimmed.contains(':') && (trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains('(')))
        || (trimmed.starts_with("File \"") && trimmed.contains(", line "))
        || is_numbered_backtrace_frame(trimmed)
    {
        return true;
    }
    // Long uninterrupted base64/hex tokens (> 64 chars with no spaces).
    if trimmed.len() > 64 && !trimmed.contains(' ') && trimmed.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'_' | b'-')) {
        return true;
    }
    false
}

fn is_numbered_backtrace_frame(trimmed: &str) -> bool {
    let Some((num, rest)) = trimmed.split_once(':') else {
        return false;
    };
    !num.is_empty()
        && num.bytes().all(|b| b.is_ascii_digit())
        && (rest.trim_start().starts_with("0x") || rest.contains("::"))
}

fn redact_secrets(line: &str) -> String {
    let mut tokens: Vec<String> = Vec::new();
    let mut skip_next_bearer = false;
    for raw_tok in line.split_whitespace() {
        if skip_next_bearer {
            skip_next_bearer = false;
            continue;
        }
        let stripped = raw_tok.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']' | '`'));
        if stripped.eq_ignore_ascii_case("bearer") {
            skip_next_bearer = true;
            continue;
        }
        if looks_like_secret_token(stripped) {
            continue;
        }
        tokens.push(raw_tok.to_owned());
    }
    tokens.join(" ")
}

fn looks_like_secret_token(tok: &str) -> bool {
    // KEY=VALUE secret env assignments.
    if let Some((lhs, rhs)) = tok.split_once('=') {
        let upper = lhs.to_ascii_uppercase();
        if (upper.contains("API_KEY")
            || upper.contains("SECRET")
            || upper.contains("TOKEN")
            || upper.contains("PASSWORD")
            || upper.contains("CREDENTIAL"))
            && !rhs.is_empty()
        {
            return true;
        }
    }
    // Well-known API key prefixes.
    let prefixes = [
        "sk-",
        "sk_live_",
        "sk_test_",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "AIza",
        "xoxb-",
        "xoxp-",
        "AKIA",
    ];
    prefixes
        .iter()
        .any(|p| tok.starts_with(p) && tok.len() >= p.len() + 6)
}

fn strip_inline_markdown(line: &str) -> String {
    let trimmed = line.trim_start_matches(['#', '>', '-', '*']).trim_start();
    trimmed.replace("**", "").replace('`', "")
}

fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn truncate_for_speech(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut end_byte = 0;
    for (idx, (byte_idx, ch)) in text.char_indices().enumerate() {
        if idx >= max_chars {
            break;
        }
        end_byte = byte_idx + ch.len_utf8();
    }
    let slice = &text[..end_byte];
    // Prefer ending cleanly at a sentence boundary in the latter half.
    if let Some(pos) = slice.rfind(['。', '.', '!', '?', '！', '？'])
        && pos > slice.len() / 2
    {
        let ch = slice[pos..].chars().next().unwrap();
        return slice[..pos + ch.len_utf8()].to_owned();
    }
    format!("{}…", slice.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_orders_urgent_before_result_before_progress_and_coalesces_progress() {
        let mut q = SpeechQueue::new();
        assert!(q.is_empty());

        let p1 = q.push(SpeechPriority::Progress, "plan", "Step 1: reading files.");
        assert!(p1.enqueued);
        assert!(!p1.preempt_progress);

        let p2 = q.push(SpeechPriority::Progress, "plan", "Step 2: running tests.");
        assert!(p2.enqueued);
        assert_eq!(q.len(), 1, "newer progress must coalesce over unread progress");

        let r1 = q.push(SpeechPriority::Result, "done", "Finished updating the config.");
        assert!(r1.enqueued);
        assert!(!r1.preempt_progress);

        let u1 = q.push(SpeechPriority::Urgent, "approval", "Approval required before running command.");
        assert!(u1.enqueued);
        assert!(u1.preempt_progress);

        assert_eq!(q.len(), 3);
        assert_eq!(q.pop().unwrap().priority, SpeechPriority::Urgent);
        assert_eq!(q.pop().unwrap().priority, SpeechPriority::Result);
        let progress = q.pop().unwrap();
        assert_eq!(progress.priority, SpeechPriority::Progress);
        assert_eq!(progress.text, "Step 2: running tests.");
        assert!(q.pop().is_none());
    }

    #[test]
    fn sanitizer_strips_code_blocks_stack_traces_diffs_and_secrets() {
        let pem_begin = format!("-----{} {}-----", "BEGIN", "PRIVATE KEY");
        let pem_end = format!("-----{} {}-----", "END", "PRIVATE KEY");
        let fake_jwt = format!("{}.payload.sig", "eyJhbGciOiJIUzI1NiJ9");
        let fake_sk_1 = format!("{}{}", "sk-live-", "1234567890abcdef");
        let fake_sk_2 = format!("{}{}", "sk-proj-", "999999999999");
        let raw = format!(
            "\nChecked the repository and found one issue.\n\
```rust\n\
fn secret() {{\n\
    let x = 1;\n\
}}\n\
```\n\
stack backtrace:\n\
   0: 0x000055555555 rust_begin_unwind\n\
   1: core::panicking::panic_fmt\n\
Traceback (most recent call last):\n\
  File \"/app/main.py\", line 42, in run\n\
    at Object.run (/app/index.js:12:4)\n\
diff --git a/foo.rs b/foo.rs\n\
@@ -1,3 +1,3 @@\n\
OPENAI_API_KEY={fake_sk_1} Bearer {fake_jwt}\n\
Token {fake_sk_2} should never be spoken.\n\
{pem_begin}\n\
FAKEPEMBODYLINEFORUNITTESTONLY0123456789\n\
{pem_end}\n\
Summary: tests passed after the fix.\n"
        );
        let clean = sanitize_for_speech(&raw).expect("prose remains");
        assert!(clean.contains("Checked the repository and found one issue."));
        assert!(clean.contains("Summary: tests passed after the fix."));
        assert!(!clean.contains("fn secret"));
        assert!(!clean.contains("backtrace"));
        assert!(!clean.contains("Traceback"));
        assert!(!clean.contains("diff --git"));
        assert!(!clean.contains("sk-live-"));
        assert!(!clean.contains("sk-proj-"));
        assert!(!clean.contains("eyJhbGci"));
        assert!(!clean.contains("PRIVATE KEY"));
        assert!(!clean.contains("FAKEPEMBODY"));
    }

    #[test]
    fn sanitizer_returns_none_for_code_only_or_stack_trace_only_output() {
        assert_eq!(sanitize_for_speech("```rust\nlet x = 1;\n```"), None);
        assert_eq!(
            sanitize_for_speech("stack backtrace:\n  0: 0x1234 foo::bar\n"),
            None
        );
        assert_eq!(sanitize_for_speech("   \n\t  "), None);
    }

    #[test]
    fn sanitizer_truncates_long_text_cleanly_on_utf8_boundaries() {
        let long = "これは進捗の報告です。".repeat(40);
        let clean = sanitize_for_speech(&long).unwrap();
        assert!(clean.chars().count() <= MAX_SPOKEN_CHARS + 1);
        assert!(clean.ends_with('。') || clean.ends_with('…'));
    }
}
