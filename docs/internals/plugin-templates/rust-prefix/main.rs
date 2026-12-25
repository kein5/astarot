// Minimal ASTAROT protocol 2 plugin template in Rust (standard library only).
// Build:
//   Linux:   rustc --edition=2024 -O main.rs -o rust_prefix
//   Windows: rustc --edition=2024 -O -C strip=symbols main.rs -o rust_prefix.exe
use std::{
    env, fs,
    io::{self, Read},
    path::PathBuf,
};

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

enum Json {
    String(String),
    Int(i64),
    Bool(bool),
    Object(Vec<(String, Json)>),
    Other,
}

impl<'a> Parser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn expect(&mut self, ch: u8) -> io::Result<()> {
        if self.peek() == Some(ch) {
            self.pos += 1;
            Ok(())
        } else {
            Err(io::ErrorKind::InvalidData.into())
        }
    }

    fn parse_hex4(&mut self) -> io::Result<u16> {
        if self.pos + 4 > self.bytes.len() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let s = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
            .map_err(|_| io::ErrorKind::InvalidData)?;
        self.pos += 4;
        u16::from_str_radix(s, 16).map_err(|_| io::ErrorKind::InvalidData.into())
    }

    fn parse_string(&mut self) -> io::Result<String> {
        self.expect(b'"')?;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    if self.pos >= self.bytes.len() {
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                    let esc = self.bytes[self.pos];
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                if self.pos + 2 > self.bytes.len()
                                    || &self.bytes[self.pos..self.pos + 2] != b"\\u"
                                {
                                    return Err(io::ErrorKind::InvalidData.into());
                                }
                                self.pos += 2;
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err(io::ErrorKind::InvalidData.into());
                                }
                                let combined = 0x10000
                                    + (((u32::from(code) - 0xD800) << 10)
                                        | (u32::from(low) - 0xDC00));
                                out.push(
                                    char::from_u32(combined)
                                        .ok_or(io::ErrorKind::InvalidData)?,
                                );
                            } else {
                                out.push(
                                    char::from_u32(u32::from(code))
                                        .ok_or(io::ErrorKind::InvalidData)?,
                                );
                            }
                        }
                        _ => return Err(io::ErrorKind::InvalidData.into()),
                    }
                }
                _ if b < 0x20 => return Err(io::ErrorKind::InvalidData.into()),
                _ => {
                    let start = self.pos - 1;
                    let s = std::str::from_utf8(&self.bytes[start..])
                        .map_err(|_| io::ErrorKind::InvalidData)?;
                    let ch = s.chars().next().ok_or(io::ErrorKind::InvalidData)?;
                    out.push(ch);
                    self.pos = start + ch.len_utf8();
                }
            }
        }
        Err(io::ErrorKind::InvalidData.into())
    }

    fn parse_object(&mut self) -> io::Result<Vec<(String, Json)>> {
        self.expect(b'{')?;
        let mut entries = Vec::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(entries);
        }
        loop {
            let key = self.parse_string()?;
            self.expect(b':')?;
            let val = self.parse_value()?;
            entries.push((key, val));
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(entries);
                }
                _ => return Err(io::ErrorKind::InvalidData.into()),
            }
        }
    }

    fn parse_array(&mut self) -> io::Result<()> {
        self.expect(b'[')?;
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(());
        }
        loop {
            let _ = self.parse_value()?;
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(());
                }
                _ => return Err(io::ErrorKind::InvalidData.into()),
            }
        }
    }

    fn parse_value(&mut self) -> io::Result<Json> {
        match self.peek() {
            Some(b'"') => Ok(Json::String(self.parse_string()?)),
            Some(b'{') => Ok(Json::Object(self.parse_object()?)),
            Some(b'[') => {
                self.parse_array()?;
                Ok(Json::Other)
            }
            Some(b't') if self.bytes.get(self.pos..self.pos + 4) == Some(b"true") => {
                self.pos += 4;
                Ok(Json::Bool(true))
            }
            Some(b'f') if self.bytes.get(self.pos..self.pos + 5) == Some(b"false") => {
                self.pos += 5;
                Ok(Json::Bool(false))
            }
            Some(b'n') if self.bytes.get(self.pos..self.pos + 4) == Some(b"null") => {
                self.pos += 4;
                Ok(Json::Other)
            }
            Some(b'-' | b'0'..=b'9') => {
                let start = self.pos;
                while self.pos < self.bytes.len()
                    && matches!(
                        self.bytes[self.pos],
                        b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
                    )
                {
                    self.pos += 1;
                }
                let raw = std::str::from_utf8(&self.bytes[start..self.pos])
                    .map_err(|_| io::ErrorKind::InvalidData)?;
                if let Ok(n) = raw.parse::<i64>() {
                    Ok(Json::Int(n))
                } else {
                    let _: f64 = raw.parse().map_err(|_| io::ErrorKind::InvalidData)?;
                    Ok(Json::Other)
                }
            }
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn apply_dictionary(mut text: String) -> String {
    let Some(files_dir) = env::var_os("ASTAROT_PLUGIN_FILES_DIR") else {
        return text;
    };
    let path = PathBuf::from(files_dir).join("data").join("dict.tsv");
    let Ok(contents) = fs::read_to_string(path) else {
        return text;
    };
    for line in contents.lines() {
        if let Some((from, to)) = line.split_once('\t')
            && !from.is_empty()
        {
            text = text.replace(from, to);
        }
    }
    text
}

fn main() -> io::Result<()> {
    let mut input = String::new();
    io::stdin().take(65537).read_to_string(&mut input)?;
    let mut parser = Parser::new(&input);
    let root = parser.parse_object()?;

    let mut text = None;
    let mut prefix = String::from("[TAG] ");
    let mut repeat: usize = 1;
    let mut uppercase = false;
    let mut position = String::from("start");

    for (key, val) in root {
        match (key.as_str(), val) {
            ("text", Json::String(s)) => text = Some(s),
            ("params", Json::Object(params)) => {
                for (pk, pv) in params {
                    match (pk.as_str(), pv) {
                        ("prefix", Json::String(s)) => prefix = s,
                        ("repeat", Json::Int(n)) if (1..=3).contains(&n) => repeat = n as usize,
                        ("uppercase", Json::Bool(b)) => uppercase = b,
                        ("position", Json::String(s)) if s == "start" || s == "end" => {
                            position = s;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    let mut body = apply_dictionary(text.ok_or(io::ErrorKind::InvalidData)?);
    if uppercase {
        body = body.to_uppercase();
    }
    let tag = prefix.repeat(repeat);
    let result = if position == "end" {
        format!("{body}{tag}")
    } else {
        format!("{tag}{body}")
    };
    print!("{{\"text\":{}}}", escape_json(&result));
    Ok(())
}
