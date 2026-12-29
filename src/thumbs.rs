use std::collections::{HashMap, HashSet};
use std::panic;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use rune::{Pixels, Waker};

use crate::images;

type Request = (usize, PathBuf);
type Decoded = (usize, Option<Pixels>);

/// Filmstrip thumbnails by gallery index, decoded one at a time off the UI thread.
#[derive(Default)]
pub struct Thumbs {
    ready: HashMap<usize, Option<Pixels>>,
    requested: HashSet<usize>,
    worker: Option<(Sender<Request>, Receiver<Decoded>)>,
}

impl Thumbs {
    pub fn start(&mut self, waker: Waker) {
        let (requests, queue) = mpsc::channel();
        let (results, done) = mpsc::channel();
        thread::spawn(move || work(&queue, &results, &waker));
        self.worker = Some((requests, done));
    }

    pub fn request(&mut self, index: usize, path: PathBuf) {
        if let Some((requests, _)) = &self.worker
            && self.requested.insert(index)
        {
            let _ = requests.send((index, path));
        }
    }

    pub fn insert(&mut self, index: usize, thumb: Option<Pixels>) {
        self.requested.insert(index);
        self.ready.insert(index, thumb);
    }

    /// Collects finished thumbnails. Returns whether any arrived.
    pub fn take(&mut self) -> bool {
        let Some((_, done)) = &self.worker else {
            return false;
        };
        let before = self.ready.len();
        for (index, thumb) in done.try_iter() {
            self.ready.entry(index).or_insert(thumb);
        }
        self.ready.len() > before
    }

    pub fn get(&self, index: usize) -> Option<&Pixels> {
        self.ready.get(&index)?.as_ref()
    }
}

fn work(queue: &Receiver<Request>, results: &Sender<Decoded>, waker: &Waker) {
    let mut pending = Vec::new();
    while let Ok(request) = queue.recv() {
        pending.push(request);
        // Newest first, so the thumbnails on screen now beat ones scrolled past.
        while let Some((index, path)) = pending.pop() {
            // One corrupt file must not end the worker.
            let thumb = panic::catch_unwind(|| images::decode(&path).ok())
                .ok()
                .flatten()
                .and_then(|image| images::thumbnail(&image.pixels));
            if results.send((index, thumb)).is_err() {
                return;
            }
            waker();
            pending.extend(queue.try_iter());
        }
    }
}
