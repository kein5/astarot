//! Bounded, linear-time regular expression engine (Thompson NFA / PikeVM) for `core.text_replace`.
//!
//! Designed with zero external crate dependencies and strict resource caps so user-authored
//! patterns can never cause exponential backtracking (ReDoS) or unbounded memory growth:
//! - Guaranteed `O(m * n)` matching time via lockstep NFA simulation (PikeVM).
//! - Caps pattern length, compiled instruction count, bounded repetition counts, capture groups,
//!   and grouping nesting depth.
//! - Supports Unicode literals, `.`, character classes `[...]` / `[^...]`, shorthand classes
//!   `\d \D \w \W \s \S`, anchors `^ $ \b \B`, quantifiers `* + ? *? +? ?? {n} {n,} {n,m}`,
//!   grouping `(...)` / `(?:...)`, alternation `|`, case-insensitive matching, and replacement
//!   substitution (`$0`, `$&`, `$1`..`$9`, `${1}`..`${9}`, `$$`).

use std::fmt;

/// Maximum pattern length in Unicode scalar values (matches `TEXT_FIND_MAX_CHARS`).
pub const MAX_PATTERN_CHARS: usize = 256;
/// Maximum compiled PikeVM instructions per pattern.
const MAX_INSTRUCTIONS: usize = 1024;
/// Maximum numeric bound allowed in `{n,m}` repetitions.
const MAX_REPEAT_COUNT: usize = 64;
/// Maximum number of numbered capture groups (`$1`..`$9`).
const MAX_CAPTURES: usize = 9;
/// Maximum parenthesis nesting depth.
const MAX_NESTING_DEPTH: usize = 16;

/// Total capture slot pairs (`0` = full match, `1..=MAX_CAPTURES` = groups).
const NUM_SLOTS: usize = (MAX_CAPTURES + 1) * 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegexError {
    pub message: String,
}

impl RegexError {
    fn new(msg: impl Into<String>) -> Self {
        Self { message: msg.into() }
    }
}

impl fmt::Display for RegexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RegexError {}

/// Validates a regex pattern without compiling it for a specific case sensitivity.
pub fn validate_regex_pattern(pattern: &str) -> Result<(), RegexError> {
    compile_regex(pattern, true).map(|_| ())
}

/// Compiles `pattern` into a linear-time PikeVM matcher.
pub fn compile_regex(pattern: &str, case_sensitive: bool) -> Result<LiteRegex, RegexError> {
    if pattern.chars().count() > MAX_PATTERN_CHARS {
        return Err(RegexError::new(format!(
            "regex pattern exceeds {MAX_PATTERN_CHARS} characters"
        )));
    }
    let chars: Vec<char> = pattern.chars().collect();
    let mut parser = Parser {
        chars: &chars,
        pos: 0,
        captures: 0,
        depth: 0,
    };
    let ast = parser.parse_alternation()?;
    if parser.pos != chars.len() {
        return Err(RegexError::new("unexpected closing parenthesis in regex"));
    }
    let mut compiler = Compiler {
        insts: Vec::new(),
        case_sensitive,
    };
    compiler.push(Inst::Save(0))?;
    compiler.compile(&ast)?;
    compiler.push(Inst::Save(1))?;
    compiler.push(Inst::Match)?;
    Ok(LiteRegex {
        insts: compiler.insts,
        num_captures: parser.captures,
        case_sensitive,
    })
}

#[derive(Clone, Debug)]
enum ClassItem {
    Single(char),
    Range(char, char),
    Digit,
    NonDigit,
    Word,
    NonWord,
    Space,
    NonSpace,
}

#[derive(Clone, Debug)]
struct CharClass {
    negated: bool,
    items: Vec<ClassItem>,
}

#[derive(Clone, Copy, Debug)]
enum AnchorKind {
    Start,
    End,
    WordBoundary,
    NonWordBoundary,
}

#[derive(Clone, Debug)]
enum Ast {
    Empty,
    Literal(char),
    Any,
    Class(CharClass),
    Anchor(AnchorKind),
    Concat(Vec<Ast>),
    Alt(Vec<Ast>),
    Repeat {
        inner: Box<Ast>,
        min: usize,
        max: Option<usize>,
        greedy: bool,
    },
    Group {
        index: Option<usize>,
        inner: Box<Ast>,
    },
}

struct Parser<'a> {
    chars: &'a [char],
    pos: usize,
    captures: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next_char(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    fn parse_alternation(&mut self) -> Result<Ast, RegexError> {
        let mut branches = vec![self.parse_concat()?];
        while self.peek() == Some('|') {
            self.pos += 1;
            branches.push(self.parse_concat()?);
        }
        if branches.len() == 1 {
            Ok(branches.pop().unwrap())
        } else {
            Ok(Ast::Alt(branches))
        }
    }

    fn parse_concat(&mut self) -> Result<Ast, RegexError> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == ')' || c == '|' {
                break;
            }
            items.push(self.parse_quantified()?);
        }
        match items.len() {
            0 => Ok(Ast::Empty),
            1 => Ok(items.pop().unwrap()),
            _ => Ok(Ast::Concat(items)),
        }
    }

    fn parse_quantified(&mut self) -> Result<Ast, RegexError> {
        let mut atom = self.parse_atom()?;
        while let Some(c) = self.peek() {
            let (min, max) = match c {
                '*' => {
                    self.pos += 1;
                    (0, None)
                }
                '+' => {
                    self.pos += 1;
                    (1, None)
                }
                '?' => {
                    self.pos += 1;
                    (0, Some(1))
                }
                '{' => {
                    if let Some(bounds) = self.try_parse_brace_quantifier()? {
                        bounds
                    } else {
                        break;
                    }
                }
                _ => break,
            };
            if matches!(atom, Ast::Anchor(_)) {
                return Err(RegexError::new("cannot quantify an anchor"));
            }
            let greedy = if self.peek() == Some('?') {
                self.pos += 1;
                false
            } else {
                true
            };
            atom = Ast::Repeat {
                inner: Box::new(atom),
                min,
                max,
                greedy,
            };
        }
        Ok(atom)
    }

    fn try_parse_brace_quantifier(&mut self) -> Result<Option<(usize, Option<usize>)>, RegexError> {
        let save = self.pos;
        if self.next_char() != Some('{') {
            return Ok(None);
        }
        let Some(min) = self.parse_usize() else {
            self.pos = save;
            return Ok(None);
        };
        let max = match self.peek() {
            Some('}') => {
                self.pos += 1;
                Some(min)
            }
            Some(',') => {
                self.pos += 1;
                if self.peek() == Some('}') {
                    self.pos += 1;
                    None
                } else if let Some(m) = self.parse_usize() {
                    if self.next_char() != Some('}') {
                        self.pos = save;
                        return Ok(None);
                    }
                    Some(m)
                } else {
                    self.pos = save;
                    return Ok(None);
                }
            }
            _ => {
                self.pos = save;
                return Ok(None);
            }
        };
        if min > MAX_REPEAT_COUNT || max.is_some_and(|m| m > MAX_REPEAT_COUNT) {
            return Err(RegexError::new(format!(
                "repetition count exceeds limit of {MAX_REPEAT_COUNT}"
            )));
        }
        if let Some(m) = max
            && m < min
        {
            return Err(RegexError::new("invalid repetition range: max < min"));
        }
        Ok(Some((min, max)))
    }

    fn parse_usize(&mut self) -> Option<usize> {
        let start = self.pos;
        let mut val: usize = 0;
        while let Some(c) = self.peek() {
            if let Some(d) = c.to_digit(10) {
                val = val.saturating_mul(10).saturating_add(d as usize);
                self.pos += 1;
            } else {
                break;
            }
        }
        (self.pos > start).then_some(val)
    }

    fn parse_atom(&mut self) -> Result<Ast, RegexError> {
        let c = self
            .next_char()
            .ok_or_else(|| RegexError::new("unexpected end of regex"))?;
        match c {
            '.' => Ok(Ast::Any),
            '^' => Ok(Ast::Anchor(AnchorKind::Start)),
            '$' => Ok(Ast::Anchor(AnchorKind::End)),
            '*' | '+' | '?' => Err(RegexError::new(format!("nothing to repeat before `{c}`"))),
            '(' => self.parse_group(),
            '[' => self.parse_class(),
            '\\' => self.parse_escape(),
            other => Ok(Ast::Literal(other)),
        }
    }

    fn parse_group(&mut self) -> Result<Ast, RegexError> {
        if self.depth >= MAX_NESTING_DEPTH {
            return Err(RegexError::new("regex group nesting too deep"));
        }
        self.depth += 1;
        let index = if self.peek() == Some('?') {
            self.pos += 1;
            if self.next_char() != Some(':') {
                return Err(RegexError::new(
                    "unsupported group modifier (only `(?:...)` non-capturing groups are supported)",
                ));
            }
            None
        } else {
            if self.captures >= MAX_CAPTURES {
                return Err(RegexError::new(format!(
                    "regex exceeds maximum of {MAX_CAPTURES} capture groups"
                )));
            }
            self.captures += 1;
            Some(self.captures)
        };
        let inner = self.parse_alternation()?;
        if self.next_char() != Some(')') {
            return Err(RegexError::new("unclosed parenthesis in regex"));
        }
        self.depth -= 1;
        Ok(Ast::Group {
            index,
            inner: Box::new(inner),
        })
    }

    fn parse_escape(&mut self) -> Result<Ast, RegexError> {
        let c = self
            .next_char()
            .ok_or_else(|| RegexError::new("trailing backslash in regex"))?;
        match c {
            'd' => Ok(Ast::Class(CharClass {
                negated: false,
                items: vec![ClassItem::Digit],
            })),
            'D' => Ok(Ast::Class(CharClass {
                negated: false,
                items: vec![ClassItem::NonDigit],
            })),
            'w' => Ok(Ast::Class(CharClass {
                negated: false,
                items: vec![ClassItem::Word],
            })),
            'W' => Ok(Ast::Class(CharClass {
                negated: false,
                items: vec![ClassItem::NonWord],
            })),
            's' => Ok(Ast::Class(CharClass {
                negated: false,
                items: vec![ClassItem::Space],
            })),
            'S' => Ok(Ast::Class(CharClass {
                negated: false,
                items: vec![ClassItem::NonSpace],
            })),
            'b' => Ok(Ast::Anchor(AnchorKind::WordBoundary)),
            'B' => Ok(Ast::Anchor(AnchorKind::NonWordBoundary)),
            'n' => Ok(Ast::Literal('\n')),
            'r' => Ok(Ast::Literal('\r')),
            't' => Ok(Ast::Literal('\t')),
            '1'..='9' => Err(RegexError::new(
                "backreferences are not supported in linear-time regex mode",
            )),
            other => Ok(Ast::Literal(other)),
        }
    }

    fn parse_class(&mut self) -> Result<Ast, RegexError> {
        let negated = if self.peek() == Some('^') {
            self.pos += 1;
            true
        } else {
            false
        };
        let mut items = Vec::new();
        let mut first = true;
        while let Some(c) = self.next_char() {
            if c == ']' && !first {
                return Ok(Ast::Class(CharClass { negated, items }));
            }
            first = false;
            let item = if c == '\\' {
                self.parse_class_escape()?
            } else {
                ClassItem::Single(c)
            };
            if let ClassItem::Single(start) = item
                && self.peek() == Some('-')
                && self.chars.get(self.pos + 1).is_some_and(|&next| next != ']')
            {
                self.pos += 1; // consume '-'
                let end_raw = self
                    .next_char()
                    .ok_or_else(|| RegexError::new("unclosed character class"))?;
                let end_item = if end_raw == '\\' {
                    self.parse_class_escape()?
                } else {
                    ClassItem::Single(end_raw)
                };
                let ClassItem::Single(end) = end_item else {
                    return Err(RegexError::new("invalid character class range"));
                };
                if end < start {
                    return Err(RegexError::new("character class range out of order"));
                }
                items.push(ClassItem::Range(start, end));
            } else {
                items.push(item);
            }
        }
        Err(RegexError::new("unclosed character class"))
    }

    fn parse_class_escape(&mut self) -> Result<ClassItem, RegexError> {
        let c = self
            .next_char()
            .ok_or_else(|| RegexError::new("trailing backslash inside character class"))?;
        Ok(match c {
            'd' => ClassItem::Digit,
            'D' => ClassItem::NonDigit,
            'w' => ClassItem::Word,
            'W' => ClassItem::NonWord,
            's' => ClassItem::Space,
            'S' => ClassItem::NonSpace,
            'n' => ClassItem::Single('\n'),
            'r' => ClassItem::Single('\r'),
            't' => ClassItem::Single('\t'),
            other => ClassItem::Single(other),
        })
    }
}

#[derive(Clone, Debug)]
enum Inst {
    Char(char),
    Any,
    Class(CharClass),
    Anchor(AnchorKind),
    Jump(usize),
    Split(usize, usize),
    Save(usize),
    Match,
}

struct Compiler {
    insts: Vec<Inst>,
    case_sensitive: bool,
}

impl Compiler {
    fn push(&mut self, inst: Inst) -> Result<usize, RegexError> {
        if self.insts.len() >= MAX_INSTRUCTIONS {
            return Err(RegexError::new("regex pattern is too complex"));
        }
        let idx = self.insts.len();
        self.insts.push(inst);
        Ok(idx)
    }

    fn compile(&mut self, ast: &Ast) -> Result<(), RegexError> {
        match ast {
            Ast::Empty => Ok(()),
            Ast::Literal(c) => {
                let ch = if self.case_sensitive { *c } else { fold_char(*c) };
                self.push(Inst::Char(ch))?;
                Ok(())
            }
            Ast::Any => {
                self.push(Inst::Any)?;
                Ok(())
            }
            Ast::Class(cls) => {
                self.push(Inst::Class(cls.clone()))?;
                Ok(())
            }
            Ast::Anchor(kind) => {
                self.push(Inst::Anchor(*kind))?;
                Ok(())
            }
            Ast::Concat(items) => {
                for item in items {
                    self.compile(item)?;
                }
                Ok(())
            }
            Ast::Alt(branches) => {
                if branches.is_empty() {
                    return Ok(());
                }
                let mut jumps = Vec::new();
                for (idx, branch) in branches.iter().enumerate() {
                    let is_last = idx + 1 == branches.len();
                    if is_last {
                        self.compile(branch)?;
                    } else {
                        let split_idx = self.push(Inst::Split(0, 0))?;
                        let left_start = self.insts.len();
                        self.compile(branch)?;
                        let jump_idx = self.push(Inst::Jump(0))?;
                        let right_start = self.insts.len();
                        self.insts[split_idx] = Inst::Split(left_start, right_start);
                        jumps.push(jump_idx);
                    }
                }
                let end = self.insts.len();
                for j in jumps {
                    self.insts[j] = Inst::Jump(end);
                }
                Ok(())
            }
            Ast::Group { index, inner } => {
                if let Some(i) = *index {
                    self.push(Inst::Save(i * 2))?;
                    self.compile(inner)?;
                    self.push(Inst::Save(i * 2 + 1))?;
                } else {
                    self.compile(inner)?;
                }
                Ok(())
            }
            Ast::Repeat {
                inner,
                min,
                max,
                greedy,
            } => {
                for _ in 0..*min {
                    self.compile(inner)?;
                }
                match max {
                    Some(m) => {
                        for _ in *min..*m {
                            let split_idx = self.push(Inst::Split(0, 0))?;
                            let body_start = self.insts.len();
                            self.compile(inner)?;
                            let after = self.insts.len();
                            self.insts[split_idx] = if *greedy {
                                Inst::Split(body_start, after)
                            } else {
                                Inst::Split(after, body_start)
                            };
                        }
                    }
                    None => {
                        let loop_start = self.insts.len();
                        let split_idx = self.push(Inst::Split(0, 0))?;
                        let body_start = self.insts.len();
                        self.compile(inner)?;
                        self.push(Inst::Jump(loop_start))?;
                        let after = self.insts.len();
                        self.insts[split_idx] = if *greedy {
                            Inst::Split(body_start, after)
                        } else {
                            Inst::Split(after, body_start)
                        };
                    }
                }
                Ok(())
            }
        }
    }
}

fn fold_char(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn matches_class(cls: &CharClass, c: char, case_sensitive: bool) -> bool {
    let target = if case_sensitive { c } else { fold_char(c) };
    let matched = cls.items.iter().any(|item| match item {
        ClassItem::Single(s) => {
            let s = if case_sensitive { *s } else { fold_char(*s) };
            target == s
        }
        ClassItem::Range(a, b) => {
            if case_sensitive {
                target >= *a && target <= *b
            } else {
                // Check both original and folded char against folded bounds for ASCII/Unicode ranges.
                (c >= *a && c <= *b) || (target >= fold_char(*a) && target <= fold_char(*b))
            }
        }
        ClassItem::Digit => c.is_ascii_digit(),
        ClassItem::NonDigit => !c.is_ascii_digit(),
        ClassItem::Word => is_word_char(c),
        ClassItem::NonWord => !is_word_char(c),
        ClassItem::Space => c.is_whitespace(),
        ClassItem::NonSpace => !c.is_whitespace(),
    });
    if cls.negated { !matched } else { matched }
}

fn anchor_matches(kind: AnchorKind, chars: &[char], pos: usize) -> bool {
    match kind {
        AnchorKind::Start => pos == 0,
        AnchorKind::End => pos == chars.len(),
        AnchorKind::WordBoundary => {
            let prev = pos.checked_sub(1).and_then(|i| chars.get(i)).copied().is_some_and(is_word_char);
            let next = chars.get(pos).copied().is_some_and(is_word_char);
            prev != next
        }
        AnchorKind::NonWordBoundary => {
            let prev = pos.checked_sub(1).and_then(|i| chars.get(i)).copied().is_some_and(is_word_char);
            let next = chars.get(pos).copied().is_some_and(is_word_char);
            prev == next
        }
    }
}

/// Compiled linear-time regular expression.
#[derive(Clone, Debug)]
pub struct LiteRegex {
    insts: Vec<Inst>,
    num_captures: usize,
    case_sensitive: bool,
}

#[derive(Clone)]
struct Thread {
    pc: usize,
    slots: [Option<usize>; NUM_SLOTS],
}

impl LiteRegex {
    /// Finds the leftmost-first match starting at or after char index `start_pos`.
    fn find_at(&self, chars: &[char], start_pos: usize) -> Option<[Option<usize>; NUM_SLOTS]> {
        let mut current: Vec<Thread> = Vec::new();
        let mut next: Vec<Thread> = Vec::new();
        let mut seen = vec![0u64; self.insts.len()];
        let mut gen_id: u64 = 0;
        let mut best: Option<[Option<usize>; NUM_SLOTS]> = None;

        for pos in start_pos..=chars.len() {
            // Only spawn a new start thread if we haven't already found a match starting earlier.
            if best.is_none() {
                gen_id += 1;
                for t in &current {
                    seen[t.pc] = gen_id;
                }
                let init = Thread {
                    pc: 0,
                    slots: [None; NUM_SLOTS],
                };
                self.add_thread(&mut current, init, chars, pos, &mut seen, gen_id);
            }
            if current.is_empty() {
                if best.is_some() {
                    break;
                }
                continue;
            }
            next.clear();
            gen_id += 1;
            let cur_char = chars.get(pos).copied();
            for thread in current.drain(..) {
                match &self.insts[thread.pc] {
                    Inst::Match => {
                        best = Some(thread.slots);
                        // Leftmost-first priority: lower-priority threads in `current` are discarded.
                        break;
                    }
                    Inst::Char(expected) => {
                        if let Some(ch) = cur_char {
                            let actual = if self.case_sensitive { ch } else { fold_char(ch) };
                            if actual == *expected {
                                let advanced = Thread {
                                    pc: thread.pc + 1,
                                    slots: thread.slots,
                                };
                                self.add_thread(&mut next, advanced, chars, pos + 1, &mut seen, gen_id);
                            }
                        }
                    }
                    Inst::Any => {
                        if let Some(ch) = cur_char
                            && ch != '\n'
                        {
                            let advanced = Thread {
                                pc: thread.pc + 1,
                                slots: thread.slots,
                            };
                            self.add_thread(&mut next, advanced, chars, pos + 1, &mut seen, gen_id);
                        }
                    }
                    Inst::Class(cls) => {
                        if let Some(ch) = cur_char
                            && matches_class(cls, ch, self.case_sensitive)
                        {
                            let advanced = Thread {
                                pc: thread.pc + 1,
                                slots: thread.slots,
                            };
                            self.add_thread(&mut next, advanced, chars, pos + 1, &mut seen, gen_id);
                        }
                    }
                    Inst::Jump(_) | Inst::Split(_, _) | Inst::Save(_) | Inst::Anchor(_) => {}
                }
            }
            std::mem::swap(&mut current, &mut next);
        }
        best
    }

    fn add_thread(
        &self,
        list: &mut Vec<Thread>,
        thread: Thread,
        chars: &[char],
        pos: usize,
        seen: &mut [u64],
        gen_id: u64,
    ) {
        let mut stack = vec![thread];
        while let Some(mut t) = stack.pop() {
            if seen[t.pc] == gen_id {
                continue;
            }
            seen[t.pc] = gen_id;
            match self.insts[t.pc] {
                Inst::Jump(target) => {
                    t.pc = target;
                    stack.push(t);
                }
                Inst::Split(first, second) => {
                    // Push `second` first so `first` pops first (preserving priority order).
                    let mut alt = t.clone();
                    alt.pc = second;
                    stack.push(alt);
                    t.pc = first;
                    stack.push(t);
                }
                Inst::Save(slot) => {
                    t.slots[slot] = Some(pos);
                    t.pc += 1;
                    stack.push(t);
                }
                Inst::Anchor(kind) => {
                    if anchor_matches(kind, chars, pos) {
                        t.pc += 1;
                        stack.push(t);
                    }
                }
                Inst::Char(_) | Inst::Any | Inst::Class(_) | Inst::Match => {
                    list.push(t);
                }
            }
        }
    }

    /// Replaces all non-overlapping matches in `haystack` with `replacement`, expanding `$0`/`$&`,
    /// `$1`..`$9`, `${1}`..`${9}`, and `$$`.
    pub fn replace_all(&self, haystack: &str, replacement: &str) -> String {
        let chars: Vec<char> = haystack.chars().collect();
        let mut out = String::with_capacity(haystack.len());
        let mut pos = 0;
        let mut last_was_empty = false;

        while pos <= chars.len() {
            let search_from = if last_was_empty {
                if pos >= chars.len() {
                    break;
                }
                out.push(chars[pos]);
                pos += 1;
                pos
            } else {
                pos
            };
            let Some(slots) = self.find_at(&chars, search_from) else {
                for &c in &chars[search_from..] {
                    out.push(c);
                }
                break;
            };
            let m_start = slots[0].unwrap_or(search_from);
            let m_end = slots[1].unwrap_or(m_start);
            for &c in &chars[search_from..m_start] {
                out.push(c);
            }
            self.expand_replacement(&chars, &slots, replacement, &mut out);
            last_was_empty = m_start == m_end;
            pos = m_end;
        }
        out
    }

    fn expand_replacement(
        &self,
        chars: &[char],
        slots: &[Option<usize>; NUM_SLOTS],
        replacement: &str,
        out: &mut String,
    ) {
        let rep: Vec<char> = replacement.chars().collect();
        let mut i = 0;
        while i < rep.len() {
            if rep[i] != '$' {
                out.push(rep[i]);
                i += 1;
                continue;
            }
            if i + 1 >= rep.len() {
                out.push('$');
                break;
            }
            match rep[i + 1] {
                '$' => {
                    out.push('$');
                    i += 2;
                }
                '&' => {
                    push_group(chars, slots, 0, out);
                    i += 2;
                }
                d @ '0'..='9' => {
                    let group = (d as u8 - b'0') as usize;
                    if group <= self.num_captures {
                        push_group(chars, slots, group, out);
                    }
                    i += 2;
                }
                '{' => {
                    if let Some(close_rel) = rep[i + 2..].iter().position(|&c| c == '}') {
                        let name: String = rep[i + 2..i + 2 + close_rel].iter().collect();
                        if let Ok(group) = name.parse::<usize>()
                            && group <= self.num_captures
                        {
                            push_group(chars, slots, group, out);
                            i += 3 + close_rel;
                            continue;
                        }
                    }
                    out.push('$');
                    i += 1;
                }
                _ => {
                    out.push('$');
                    i += 1;
                }
            }
        }
    }
}

fn push_group(chars: &[char], slots: &[Option<usize>; NUM_SLOTS], group: usize, out: &mut String) {
    if let (Some(start), Some(end)) = (slots[group * 2], slots[group * 2 + 1])
        && start <= end
        && end <= chars.len()
    {
        for &c in &chars[start..end] {
            out.push(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn replaces_literals_classes_quantifiers_and_captures() {
        let re = compile_regex(r"(\w+)-(\d{2,4})", true).unwrap();
        assert_eq!(re.replace_all("room-123 and id-45", "$2:$1"), "123:room and 45:id");

        let ci = compile_regex(r"\bvrchat\b", false).unwrap();
        assert_eq!(ci.replace_all("Hello VRChat and vrchatx", "VRC"), "Hello VRC and vrchatx");

        let braced = compile_regex(r"(\d+)", true).unwrap();
        assert_eq!(braced.replace_all("v12", "[${1}0] $$"), "v[120] $");
    }

    #[test]
    fn supports_unicode_japanese_lazy_quantifiers_and_alternation() {
        let re = compile_regex(r"「(.*?)」", true).unwrap();
        assert_eq!(re.replace_all("「あいう」と「えお」", "($1)"), "(あいう)と(えお)");

        let alt = compile_regex(r"(?:えーと|あのー)[、,\s]*", true).unwrap();
        assert_eq!(alt.replace_all("えーと、今日はあのー晴れ", ""), "今日は晴れ");
    }

    #[test]
    fn handles_anchors_and_zero_width_matches_without_looping() {
        let start = compile_regex(r"^", true).unwrap();
        assert_eq!(start.replace_all("hi", "> "), "> hi");

        let end = compile_regex(r"$", true).unwrap();
        assert_eq!(end.replace_all("hi", "!"), "hi!");

        let empty_ok = compile_regex(r"a*", true).unwrap();
        assert_eq!(empty_ok.replace_all("b", "X"), "XbX");
    }

    #[test]
    fn rejects_invalid_and_oversized_patterns() {
        assert!(validate_regex_pattern("[unclosed").is_err());
        assert!(validate_regex_pattern("(unclosed").is_err());
        assert!(validate_regex_pattern("*leading").is_err());
        assert!(validate_regex_pattern(r"(a)\1").is_err());
        assert!(validate_regex_pattern("a{100}").is_err());
        assert!(validate_regex_pattern("a{5,2}").is_err());
        assert!(validate_regex_pattern(&"a".repeat(MAX_PATTERN_CHARS + 1)).is_err());
    }

    #[test]
    fn redos_pathological_pattern_runs_in_linear_time() {
        // Classic backtracking bomb `(a+)+b` against 400 `'a'`s finishes instantaneously on PikeVM.
        let re = compile_regex(r"(a+)+b", true).unwrap();
        let input = "a".repeat(400);
        let started = Instant::now();
        let out = re.replace_all(&input, "X");
        assert_eq!(out, input);
        assert!(
            started.elapsed().as_millis() < 250,
            "PikeVM took unexpectedly long: {:?}",
            started.elapsed()
        );
    }
}
