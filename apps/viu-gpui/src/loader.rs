//! Reuse decoder threads so large temporary buffers don't accumulate in
//! allocator arenas across GPUI's thread pool.
use std::{panic, path::PathBuf, sync::mpsc, thread};

use futures_channel::oneshot;
use viu_core::Gallery;

use crate::photo::{self, Photo, Texture};

pub type Loaded = Result<(Photo, Option<Texture>), String>;

type Thumbnail = (PathBuf, oneshot::Sender<Option<Texture>>);

enum Request {
    Show {
        path: PathBuf,
        next: Option<PathBuf>,
        reply: oneshot::Sender<Loaded>,
    },
    Thumbnail(Thumbnail),
}

pub struct Loader(mpsc::Sender<Request>);

impl Loader {
    pub fn new() -> Self {
        // A slow filmstrip decode must not block a new foreground selection.
        let (thumbs, jobs) = mpsc::channel::<Thumbnail>();
        thread::spawn(move || {
            for (path, reply) in jobs {
                if !reply.is_canceled() {
                    let result = panic::catch_unwind(|| photo::thumb(&path)).unwrap_or_default();
                    let _ = reply.send(result);
                }
            }
        });
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let mut ahead = None;
            for request in receive {
                process(request, &mut ahead, &thumbs);
            }
        });
        Self(send)
    }

    pub fn load(&self, gallery: &Gallery, direction: isize) -> oneshot::Receiver<Loaded> {
        let (reply, result) = oneshot::channel();
        let next =
            (gallery.len() > 1).then(|| gallery.path(gallery.neighbor(direction)).to_owned());
        let _ = self.0.send(Request::Show {
            path: gallery.current().to_owned(),
            next,
            reply,
        });
        result
    }

    pub fn thumbnail(&self, path: PathBuf) -> oneshot::Receiver<Option<Texture>> {
        let (reply, result) = oneshot::channel();
        let _ = self.0.send(Request::Thumbnail((path, reply)));
        result
    }
}

type Prepared = viu_core::Prepared<(Photo, Option<Texture>)>;

fn prefetch(path: PathBuf) -> Option<Prepared> {
    Prepared::new(path, photo::prepare_still)
}

fn process(request: Request, ahead: &mut Option<Prepared>, thumbs: &mpsc::Sender<Thumbnail>) {
    match request {
        Request::Show { path, next, reply } => {
            if reply.is_canceled() {
                return;
            }
            let result = match ahead.take().filter(|item| item.matches(&path)) {
                Some(item) => Ok(item.value),
                None => {
                    panic::catch_unwind(|| photo::load(&path).map_err(|error| error.to_string()))
                        .unwrap_or_else(|_| Err("Image decoder failed".into()))
                }
            };
            if reply.send(result).is_ok() {
                *ahead = panic::catch_unwind(|| next.and_then(prefetch)).unwrap_or_default();
            }
        }
        Request::Thumbnail((path, reply)) => {
            if reply.is_canceled() {
                return;
            }
            if let Some(item) = ahead.as_ref().filter(|item| item.matches(&path)) {
                let _ = reply.send(item.value.1.clone());
            } else {
                let _ = thumbs.send((path, reply));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};
    use std::{fs, path::Path, sync::Arc};

    fn fixture(path: &Path, red: u8) {
        RgbaImage::from_pixel(32, 16, Rgba([red, 20, 70, 255]))
            .save(path)
            .unwrap();
    }

    fn show(path: &Path, next: Option<&Path>, ahead: &mut Option<Prepared>) -> Loaded {
        let (reply, mut rx) = oneshot::channel();
        process(
            Request::Show {
                path: path.into(),
                next: next.map(Path::to_owned),
                reply,
            },
            ahead,
            &mpsc::channel().0,
        );
        rx.try_recv().unwrap().unwrap()
    }

    #[test]
    fn prefetch_reuses_the_photo_backdrop_and_filmstrip_texture() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.png");
        let b = dir.path().join("b.png");
        fixture(&a, 40);
        fixture(&b, 80);
        let mut ahead = None;
        show(&a, Some(&b), &mut ahead).unwrap();
        let cached = ahead.as_ref().unwrap();
        let image = cached.value.0.image.clone();
        let blur = cached.value.0.backdrop.clone().unwrap();
        let (reply, mut rx) = oneshot::channel();
        process(
            Request::Thumbnail((b.clone(), reply)),
            &mut ahead,
            &mpsc::channel().0,
        );
        let strip = rx.try_recv().unwrap().unwrap().unwrap();
        let (photo, thumb) = show(&b, None, &mut ahead).unwrap();
        assert!(Arc::ptr_eq(&image, &photo.image));
        assert!(Arc::ptr_eq(&blur, photo.backdrop.as_ref().unwrap()));
        assert!(Arc::ptr_eq(&strip, thumb.as_ref().unwrap()));
        assert!(ahead.is_none());
    }

    #[test]
    fn replaced_or_deleted_files_never_use_stale_photos() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.png");
        let new = dir.path().join("replacement.png");
        fixture(&path, 10);
        let mut ahead = prefetch(path.clone());
        fixture(&new, 200);
        fs::rename(new, &path).unwrap();
        let (photo, _) = show(&path, None, &mut ahead).unwrap();
        assert_eq!(photo.image.as_bytes(0).unwrap()[2], 200);
        let mut ahead = prefetch(path.clone());
        fs::remove_file(&path).unwrap();
        assert!(show(&path, None, &mut ahead).is_err());
    }

    #[test]
    fn canceled_selection_does_not_consume_the_prepared_photo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.png");
        fixture(&path, 40);
        let mut ahead = prefetch(path.clone());
        let (reply, rx) = oneshot::channel();
        drop(rx);
        process(
            Request::Show {
                path,
                next: None,
                reply,
            },
            &mut ahead,
            &mpsc::channel().0,
        );
        assert!(ahead.is_some());
    }

    #[test]
    fn speculative_budget_does_not_restrict_normal_decoding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.png");
        fixture(&path, 10);
        assert!(viu_core::prefetch(&path, 100).is_none());
        assert!(photo::load(&path).is_ok());
    }
}
