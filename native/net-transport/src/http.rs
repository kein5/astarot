//! HTTP/1.1 on a stream: a request written exactly as given, and the response's head and body.
//!
//! A response's body is framed by `Content-Length`, chunked transfer coding or the connection's
//! end (RFC 9112, section 6.3). Interim (1xx) responses are skipped. A `Content-Length` that is
//! not a number, a chunk size that is not one and a chunk whose data does not end with CRLF are
//! `InvalidData`: the framing cannot be trusted, so the answer is not.

use std::io::{self, Read, Write};

use crate::tls::Stream;

/// The Host header value for a host and port, as `http.client` writes it.
pub fn host_header(host: &str, port: u16, default_port: u16) -> String {
    let host = if host.contains(':') { format!("[{host}]") } else { host.to_string() };
    if port == default_port {
        host
    } else {
        format!("{host}:{port}")
    }
}

/// Writes a request with the headers exactly as given, in that order, and then `body`.
pub fn send_request(stream: &mut impl Write, method: &str, target: &str, headers: &[(&str, &str)], body: &[u8]) -> io::Result<()> {
    let mut head = format!("{method} {target} HTTP/1.1\r\n");
    for (name, value) in headers {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    let mut data = head.into_bytes();
    data.extend_from_slice(body);
    stream.write_all(&data)?;
    stream.flush()
}

const MAX_HEAD: usize = 64 * 1024;
const MAX_HEADERS: usize = 100;

/// A response whose head has been read; the body is read from `body`.
pub struct Response<S = Stream> {
    pub status: u16,
    /// The headers as they came, names in their own case.
    pub headers: Vec<(String, String)>,
    pub body: Body<S>,
}

impl<S> Response<S> {
    /// The first header of that name, in any case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// Reads the status line and the headers, skipping interim (1xx) responses but `101`. The head
/// may have at most 100 headers and 64 KiB; a longer or broken one is `InvalidData`, and a stream
/// that ends before it is complete is `UnexpectedEof`.
pub fn read_response<S: Read>(mut stream: S, method: &str) -> io::Result<Response<S>> {
    let mut buffer = Vec::new();
    loop {
        let (status, headers, consumed) = loop {
            let mut storage = [httparse::EMPTY_HEADER; MAX_HEADERS];
            let mut parsed = httparse::Response::new(&mut storage);
            match parsed.parse(&buffer).map_err(|_| invalid("response head"))? {
                httparse::Status::Complete(consumed) => {
                    let status = parsed.code.ok_or_else(|| invalid("status"))?;
                    let headers = parsed.headers.iter().map(|h| (h.name.to_string(), String::from_utf8_lossy(h.value).into_owned())).collect::<Vec<_>>();
                    break (status, headers, consumed);
                }
                httparse::Status::Partial => {
                    if buffer.len() > MAX_HEAD {
                        return Err(invalid("response head too long"));
                    }
                    let mut chunk = [0u8; 8192];
                    let n = stream.read(&mut chunk)?;
                    if n == 0 {
                        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "no response"));
                    }
                    buffer.extend_from_slice(&chunk[..n]);
                }
            }
        };
        buffer.drain(..consumed);
        if (100..200).contains(&status) && status != 101 {
            continue;
        }
        let find = |name: &str| headers.iter().rev().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone());
        let framing = if method == "HEAD" || status == 204 || status == 304 {
            Framing::Length(0)
        } else if find("transfer-encoding").is_some_and(|v| v.split(',').any(|coding| coding.trim().eq_ignore_ascii_case("chunked"))) {
            Framing::Chunked(ChunkState::Size)
        } else if let Some(length) = find("content-length") {
            Framing::Length(length.trim().parse::<u64>().map_err(|_| invalid("content length"))?)
        } else {
            Framing::UntilClose
        };
        return Ok(Response { status, headers, body: Body { stream, buffer, framing, ended_early: false } });
    }
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_string())
}

enum Framing {
    Length(u64),
    Chunked(ChunkState),
    UntilClose,
}

#[derive(Clone, Copy)]
enum ChunkState {
    Size,
    Data(u64),
    DataEnd,
    Done,
}

/// A response body. Each `read` returns what one read of the stream gives (Python's `read1`),
/// so a slow trickle never holds a whole buffer's worth back. A body of a known length that the
/// stream ends early just ends, and [`ended_early`](Body::ended_early) then says so. A chunked
/// body that ends early or has a broken chunk line is an error (`UnexpectedEof`, `InvalidData`).
pub struct Body<S = Stream> {
    stream: S,
    buffer: Vec<u8>,
    framing: Framing,
    ended_early: bool,
}

impl<S: Read> Body<S> {
    fn raw_read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.buffer.is_empty() {
            let n = buf.len().min(self.buffer.len());
            buf[..n].copy_from_slice(&self.buffer[..n]);
            self.buffer.drain(..n);
            return Ok(n);
        }
        self.stream.read(buf)
    }

    fn read_line(&mut self) -> io::Result<String> {
        let mut line = Vec::new();
        loop {
            let mut byte = [0u8; 1];
            if self.raw_read(&mut byte)? == 0 {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "incomplete chunked body"));
            }
            if byte[0] == b'\n' {
                break;
            }
            line.push(byte[0]);
            if line.len() > MAX_HEAD {
                return Err(invalid("chunk line too long"));
            }
        }
        Ok(String::from_utf8_lossy(&line).trim_end_matches('\r').to_string())
    }

    /// Reads up to `limit` bytes, waiting for more until the body ends or the limit is reached
    /// (Python's `read(amt)`).
    pub fn read_up_to(&mut self, limit: usize) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut chunk = vec![0u8; limit.clamp(1, 8192)];
        while out.len() < limit {
            let want = (limit - out.len()).min(chunk.len());
            let n = self.read(&mut chunk[..want])?;
            if n == 0 {
                break;
            }
            out.extend_from_slice(&chunk[..n]);
        }
        Ok(out)
    }

    /// The stream under the body, for its read wait and deadline.
    pub fn stream_mut(&mut self) -> &mut S {
        &mut self.stream
    }

    /// The bytes `Content-Length` still announces (Python's `response.length`); `None` for a
    /// body framed otherwise.
    pub fn length_remaining(&self) -> Option<u64> {
        match self.framing {
            Framing::Length(left) => Some(left),
            _ => None,
        }
    }

    /// Whether the stream ended before the bytes `Content-Length` announced.
    pub fn ended_early(&self) -> bool {
        self.ended_early
    }
}

impl<S: Read> Read for Body<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        match self.framing {
            Framing::Length(0) => Ok(0),
            Framing::Length(left) => {
                let want = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
                let n = self.raw_read(&mut buf[..want])?;
                // A connection that ends early ends the body; `ended_early` says so.
                self.ended_early |= n == 0;
                self.framing = Framing::Length(if n == 0 { 0 } else { left - n as u64 });
                Ok(n)
            }
            Framing::UntilClose => self.raw_read(buf),
            Framing::Chunked(state) => match state {
                ChunkState::Done => Ok(0),
                ChunkState::Size => {
                    let line = self.read_line()?;
                    let size = line.split(';').next().unwrap_or("").trim();
                    let size = u64::from_str_radix(size, 16).map_err(|_| invalid("chunk size"))?;
                    if size == 0 {
                        // Trailers end with an empty line.
                        while !self.read_line()?.is_empty() {}
                        self.framing = Framing::Chunked(ChunkState::Done);
                        return Ok(0);
                    }
                    self.framing = Framing::Chunked(ChunkState::Data(size));
                    self.read(buf)
                }
                ChunkState::Data(left) => {
                    let want = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
                    let n = self.raw_read(&mut buf[..want])?;
                    if n == 0 {
                        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "incomplete chunked body"));
                    }
                    let left = left - n as u64;
                    self.framing = Framing::Chunked(if left == 0 { ChunkState::DataEnd } else { ChunkState::Data(left) });
                    Ok(n)
                }
                ChunkState::DataEnd => {
                    if !self.read_line()?.is_empty() {
                        return Err(invalid("chunk end"));
                    }
                    self.framing = Framing::Chunked(ChunkState::Size);
                    self.read(buf)
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(raw: &'static [u8], method: &str) -> io::Result<Response<&'static [u8]>> {
        read_response(raw, method)
    }

    fn body(raw: &'static [u8]) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        response(raw, "GET")?.body.read_to_end(&mut out)?;
        Ok(out)
    }

    #[test]
    fn bodies_are_framed_by_length_chunks_or_the_end() {
        assert_eq!(body(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcdef").unwrap(), b"abc");
        assert_eq!(body(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3;x=y\r\nabc\r\n2\r\nde\r\n0\r\nT: v\r\n\r\n").unwrap(), b"abcde");
        assert_eq!(body(b"HTTP/1.0 200 OK\r\n\r\nxyz").unwrap(), b"xyz");
        assert_eq!(body(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n1\r\na\r\n0\r\n\r\n").unwrap(), b"a");
        assert_eq!(body(b"HTTP/1.1 204 No Content\r\n\r\nxyz").unwrap(), b"");
        assert_eq!(response(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc", "HEAD").unwrap().body.read_up_to(10).unwrap(), b"");
    }

    #[test]
    fn interim_answers_are_skipped_and_headers_kept_as_they_came() {
        let answer = response(b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nX-Name: A\r\nx-name: b\r\n\r\n", "GET").unwrap();
        assert_eq!(answer.status, 200);
        assert_eq!(answer.headers, [("X-Name".to_string(), "A".to_string()), ("x-name".to_string(), "b".to_string())]);
        assert_eq!(answer.header("X-NAME"), Some("A"));
        assert_eq!(response(b"HTTP/1.1 101 Switching Protocols\r\n\r\n", "GET").unwrap().status, 101);
    }

    #[test]
    fn a_broken_or_short_answer_is_an_error() {
        let kind = |raw: &'static [u8]| body(raw).err().map(|e| e.kind());
        assert_eq!(kind(b"HTTP/1.1 200 OK\r\nContent-Le"), Some(io::ErrorKind::UnexpectedEof));
        assert_eq!(kind(b"SPEECH 200 OK\r\n\r\n"), Some(io::ErrorKind::InvalidData));
        assert_eq!(kind(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\nab"), Some(io::ErrorKind::InvalidData));
        assert_eq!(kind(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nab"), Some(io::ErrorKind::UnexpectedEof));
        // RFC 9112: a length that is not a number, and chunk data that does not end with CRLF.
        assert_eq!(kind(b"HTTP/1.1 200 OK\r\nContent-Length: x\r\n\r\nxyz"), Some(io::ErrorKind::InvalidData));
        assert_eq!(kind(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nabXY\r\n"), Some(io::ErrorKind::InvalidData));
        // A known length that ends early just ends, and says so.
        let mut short = response(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc", "GET").unwrap();
        assert_eq!((short.body.length_remaining(), short.body.ended_early()), (Some(9), false));
        assert_eq!(short.body.read_up_to(20).unwrap(), b"abc");
        assert_eq!((short.body.length_remaining(), short.body.ended_early()), (Some(0), true));
        let mut whole = response(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc", "GET").unwrap();
        assert_eq!(whole.body.read_up_to(20).unwrap(), b"abc");
        assert!(!whole.body.ended_early());
        let mut long = b"HTTP/1.1 200 OK\r\n".to_vec();
        long.extend(std::iter::repeat_n(b'x', MAX_HEAD + 9000));
        let long: &'static [u8] = long.leak();
        assert_eq!(read_response(long, "GET").err().map(|e| e.kind()), Some(io::ErrorKind::InvalidData));
    }

    #[test]
    fn a_request_is_written_as_given() {
        let mut out = Vec::new();
        send_request(&mut out, "POST", "/v1/x?y=1", &[("Host", "h"), ("X-A", "1")], b"body").unwrap();
        assert_eq!(out, b"POST /v1/x?y=1 HTTP/1.1\r\nHost: h\r\nX-A: 1\r\n\r\nbody");
        assert_eq!([host_header("h", 443, 443), host_header("h", 8443, 443), host_header("::1", 80, 80)], ["h", "h:8443", "[::1]"]);
    }
}
