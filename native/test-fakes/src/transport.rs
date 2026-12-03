//! Downloads served from memory, in place of the network.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::{Arc, Condvar, Mutex};

use astarot_ops::downloads::transport::{Aborter, Body, Transport};
use astarot_ops::downloads::Error;

#[derive(Default)]
struct Inner {
    files: Mutex<HashMap<String, Vec<u8>>>,
    fetched: Mutex<Vec<String>>,
    held: Mutex<HashMap<String, usize>>,
    cut: Mutex<HashMap<String, usize>>,
    pieces: Mutex<HashMap<String, usize>>,
}

/// The files a test serves by URL, and a record of the URLs asked for. A URL nothing serves fails
/// to open. Clones share the files and the record.
#[derive(Clone, Default)]
pub struct Served(Arc<Inner>);

impl Served {
    pub fn new() -> Self {
        Self::default()
    }

    /// Serves `data` at `url`.
    pub fn serve(&self, url: &str, data: Vec<u8>) {
        self.0.files.lock().unwrap().insert(url.to_owned(), data);
    }

    /// The URLs opened so far, in order.
    pub fn fetched(&self) -> Vec<String> {
        self.0.fetched.lock().unwrap().clone()
    }

    /// The next opening of `url` gives a body that waits without a byte until it is aborted, as a
    /// stalled connection would; the read then fails.
    pub fn hold(&self, url: &str) {
        self.hold_after(url, 0);
    }

    /// The next opening of `url` gives its first `bytes` bytes, then waits without more until it
    /// is aborted; the read then fails.
    pub fn hold_after(&self, url: &str, bytes: usize) {
        self.0.held.lock().unwrap().insert(url.to_owned(), bytes);
    }

    /// The next opening of `url` gives its first `bytes` bytes, then fails as a dropped connection
    /// would.
    pub fn cut(&self, url: &str, bytes: usize) {
        self.0.cut.lock().unwrap().insert(url.to_owned(), bytes);
    }

    /// Every opening of `url` gives at most `size` bytes a read, as a network gives what has
    /// arrived.
    pub fn pieces(&self, url: &str, size: usize) {
        self.0.pieces.lock().unwrap().insert(url.to_owned(), size);
    }
}

impl Transport for Served {
    fn open(&self, url: &str) -> Result<Box<dyn Body>, Error> {
        self.0.fetched.lock().unwrap().push(url.to_owned());
        let data = self.0.files.lock().unwrap().get(url).cloned();
        if let Some(bytes) = self.0.held.lock().unwrap().remove(url) {
            let data = data.unwrap_or_default();
            return Ok(Box::new(Held { given: Cursor::new(data[..bytes.min(data.len())].to_vec()), aborted: Arc::default() }));
        }
        let data = data.ok_or_else(|| Error::Other("not served".into()))?;
        if let Some(bytes) = self.0.cut.lock().unwrap().remove(url) {
            return Ok(Box::new(Cut(Cursor::new(data[..bytes.min(data.len())].to_vec()))));
        }
        match self.0.pieces.lock().unwrap().get(url) {
            Some(&size) => Ok(Box::new(Pieces { data: Cursor::new(data), size })),
            None => Ok(Box::new(Cursor::new(data))),
        }
    }
}

/// A body that gives its bytes, then nothing until it is aborted.
struct Held {
    given: Cursor<Vec<u8>>,
    aborted: Arc<(Mutex<bool>, Condvar)>,
}

impl Read for Held {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self.given.read(buffer)? {
            0 => {}
            count => return Ok(count),
        }
        let (aborted, changed) = &*self.aborted;
        let mut aborted = aborted.lock().unwrap();
        while !*aborted {
            aborted = changed.wait(aborted).unwrap();
        }
        Err(std::io::ErrorKind::ConnectionAborted.into())
    }
}

impl Body for Held {
    fn aborter(&self) -> Option<Aborter> {
        let state = self.aborted.clone();
        Some(Aborter::new(move || {
            let (aborted, changed) = &*state;
            *aborted.lock().unwrap() = true;
            changed.notify_all();
        }))
    }
}

/// A body that fails once its bytes are read.
struct Cut(Cursor<Vec<u8>>);

impl Read for Cut {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self.0.read(buffer)? {
            0 => Err(std::io::ErrorKind::ConnectionReset.into()),
            count => Ok(count),
        }
    }
}

impl Body for Cut {}

/// A body that gives at most `size` bytes a read.
struct Pieces {
    data: Cursor<Vec<u8>>,
    size: usize,
}

impl Read for Pieces {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let size = self.size.min(buffer.len());
        self.data.read(&mut buffer[..size])
    }
}

impl Body for Pieces {}
