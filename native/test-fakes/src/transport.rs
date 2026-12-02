//! Downloads served from memory, in place of the network.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::sync::{Arc, Condvar, Mutex};

use astarot_ops::downloads::transport::{Aborter, Body, Transport};
use astarot_ops::downloads::Error;

#[derive(Default)]
struct Inner {
    files: Mutex<HashMap<String, Vec<u8>>>,
    fetched: Mutex<Vec<String>>,
    held: Mutex<HashSet<String>>,
    cut: Mutex<HashMap<String, usize>>,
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
        self.0.held.lock().unwrap().insert(url.to_owned());
    }

    /// The next opening of `url` gives its first `bytes` bytes, then fails as a dropped connection
    /// would.
    pub fn cut(&self, url: &str, bytes: usize) {
        self.0.cut.lock().unwrap().insert(url.to_owned(), bytes);
    }
}

impl Transport for Served {
    fn open(&self, url: &str) -> Result<Box<dyn Body>, Error> {
        self.0.fetched.lock().unwrap().push(url.to_owned());
        if self.0.held.lock().unwrap().remove(url) {
            return Ok(Box::new(Held::default()));
        }
        let data = self.0.files.lock().unwrap().get(url).cloned().ok_or_else(|| Error::Other("not served".into()))?;
        match self.0.cut.lock().unwrap().remove(url) {
            Some(bytes) => Ok(Box::new(Cut(Cursor::new(data[..bytes.min(data.len())].to_vec())))),
            None => Ok(Box::new(Cursor::new(data))),
        }
    }
}

/// A body that gives nothing until it is aborted.
#[derive(Default)]
struct Held(Arc<(Mutex<bool>, Condvar)>);

impl Read for Held {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        let (aborted, changed) = &*self.0;
        let mut aborted = aborted.lock().unwrap();
        while !*aborted {
            aborted = changed.wait(aborted).unwrap();
        }
        Err(std::io::ErrorKind::ConnectionAborted.into())
    }
}

impl Body for Held {
    fn aborter(&self) -> Option<Aborter> {
        let state = self.0.clone();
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
