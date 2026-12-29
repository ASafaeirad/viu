use std::collections::{HashMap, HashSet};
use std::panic;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use rune::{Pixels, Waker};
use viu_core::{Gallery, Prepared};

use crate::{Loaded, images};

type Job = (usize, PathBuf);

type Decoded = (usize, Option<Pixels>);

enum Request {
    Thumb(Job),
    Prepare(Job, Sender<Prepared<Loaded>>),
}

/// Filmstrip thumbnails by stable file ID, decoded one at a time off the UI thread.
#[derive(Default)]
pub struct Thumbs {
    ready: HashMap<usize, Option<Pixels>>,
    requested: HashSet<usize>,
    worker: Option<(Sender<Request>, Receiver<Decoded>)>,
    ahead: Option<Receiver<Prepared<Loaded>>>,
}

impl Thumbs {
    pub fn start(&mut self, waker: Waker) {
        let (requests, queue) = mpsc::channel();
        let (results, done) = mpsc::channel();
        thread::spawn(move || work(&queue, &results, &waker));
        self.worker = Some((requests, done));
    }

    pub fn request(&mut self, gallery: &Gallery, index: usize) {
        let id = gallery.id(index);
        if let Some((requests, _)) = &self.worker
            && self.requested.insert(id)
        {
            let _ = requests.send(Request::Thumb((id, gallery.path(index).to_owned())));
        }
    }

    pub fn prepare(&mut self, gallery: &Gallery, direction: isize) {
        if gallery.len() > 1
            && let Some((requests, _)) = &self.worker
        {
            let next = gallery.neighbor(direction);
            let job = (gallery.id(next), gallery.path(next).to_owned());
            let (send, receive) = mpsc::channel();
            self.ahead = Some(receive);
            let _ = requests.send(Request::Prepare(job, send));
        }
    }

    /// Never wait for speculative work. Dropping the receiver also discards
    /// any late result, even if a new prediction has since been requested.
    pub fn take_prepared(&mut self) -> Option<Prepared<Loaded>> {
        self.ahead.take()?.try_recv().ok()
    }

    pub fn insert(&mut self, id: usize, thumb: Option<Pixels>) {
        self.requested.insert(id);
        self.ready.insert(id, thumb);
    }

    /// Collects finished thumbnails. Returns whether any arrived.
    pub fn take(&mut self) -> bool {
        let Some((_, done)) = &self.worker else {
            return false;
        };
        let before = self.ready.len();
        for (id, thumb) in done.try_iter() {
            self.requested.insert(id);
            self.ready.entry(id).or_insert(thumb);
        }
        self.ready.len() > before
    }

    pub fn get(&self, id: usize) -> Option<&Pixels> {
        self.ready.get(&id)?.as_ref()
    }
}

/// Keep only the newest prediction, then serve newly visible cells first.
fn next_request(queue: &Receiver<Request>, pending: &mut Vec<Job>) -> Option<Request> {
    let mut next = None;
    for request in queue.try_iter() {
        match request {
            Request::Prepare(..) => next = Some(request),
            Request::Thumb(job) => pending.push(job),
        }
    }
    next.or_else(|| pending.pop().map(Request::Thumb))
        .or_else(|| queue.recv().ok())
}

fn work(queue: &Receiver<Request>, results: &Sender<Decoded>, waker: &Waker) {
    let mut pending = Vec::new();
    while let Some(request) = next_request(queue, &mut pending) {
        // A corrupt file must not end the worker. On a speculative miss,
        // leave any thumbnail request queued for the normal decoder.
        let result = match request {
            Request::Prepare((id, path), send) => {
                let Some(item) = panic::catch_unwind(|| {
                    Prepared::new(path, |data| Loaded::new(images::Image::from_raster(data)))
                })
                .unwrap_or_default() else {
                    continue;
                };
                let thumb = item.value.thumb.clone();
                if send.send(item).is_err() {
                    continue;
                }
                pending.retain(|(other, _)| *other != id);
                (id, thumb)
            }
            Request::Thumb((id, path)) => {
                let thumb = panic::catch_unwind(|| images::filmstrip(&path)).unwrap_or_default();
                (id, thumb)
            }
        };
        if results.send(result).is_err() {
            return;
        }
        waker();
    }
}
