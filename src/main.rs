#![forbid(unsafe_code)]

mod images;
#[cfg(test)]
mod tests;
mod ui;

use std::path::PathBuf;
use std::process::ExitCode;

use images::Gallery;
use rune::{AppSpec, FileDialogOptions, FileDialogs, Key, KeyEvent, Latest, Pixels, Tx};

const STEP: f32 = 1.25;

struct Viewer {
    gallery: Gallery,
    loader: Latest<Result<Pixels, String>>,
    image: Option<Result<Pixels, String>>,
    zoom: ui::Zoom,
}

impl Viewer {
    fn new(gallery: Gallery) -> Self {
        Self {
            gallery,
            loader: Latest::default(),
            image: None,
            zoom: ui::Zoom::default(),
        }
    }

    fn title(&self) -> String {
        format!("{} — Viu", self.gallery.filename())
    }

    fn load(&mut self) {
        self.zoom = ui::Zoom::default();
        self.image = None;
        self.loader
            .request(self.gallery.current().to_owned(), |path| {
                images::decode(&path).map_err(|error| error.to_string())
            });
    }

    fn navigate(&mut self, step: isize, tx: &mut Tx) {
        if self.gallery.position().1 > 1 {
            self.gallery.step(step);
            tx.set_title(self.title());
            self.load();
        }
    }

    fn on_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        match &event.key {
            Key::Left | Key::Up => self.navigate(-1, tx),
            Key::Right | Key::Down => self.navigate(1, tx),
            Key::Escape => tx.quit(),
            Key::Command(c) => return self.shortcut(*c, tx),
            Key::Text(s) => return s.parse().is_ok_and(|c| self.shortcut(c, tx)),
            _ => return false,
        }
        true
    }

    fn shortcut(&mut self, key: char, tx: &mut Tx) -> bool {
        match key {
            'q' | 'Q' => tx.quit(),
            '+' | '=' => self.zoom.by(STEP),
            '-' => self.zoom.by(1.0 / STEP),
            '0' => self.zoom = ui::Zoom::default(),
            _ => return false,
        }
        true
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let path = match std::env::args_os().nth(1) {
        Some(path) => PathBuf::from(path),
        None => {
            let options = FileDialogOptions {
                title: "Open image".into(),
                ..Default::default()
            }
            .filter("Images", images::EXTENSIONS);
            let Some(path) = pollster::block_on(FileDialogs::native().open(options))? else {
                return Ok(());
            };
            path
        }
    };
    let gallery = Gallery::open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    jxl_oxide::integration::register_image_decoding_hook();
    let viewer = Viewer::new(gallery);
    AppSpec {
        min_size: Some((400.0, 240.0)),
        setup: Some(|viewer: &mut Viewer, waker| {
            viewer.loader.set_waker(waker);
            viewer.load();
        }),
        poll: Some(|viewer, _, _| {
            let Some(image) = viewer.loader.take() else {
                return false;
            };
            if let Err(error) = &image {
                eprintln!("viu: {}: {error}", viewer.gallery.current().display());
            }
            viewer.image = Some(image);
            true
        }),
        ..AppSpec::without_init(viewer.title(), (1040.0, 740.0), ui::view)
    }
    .with_state(viewer)
    .on_key_capture(Viewer::on_key)
    .app_id("viu")
    .run();
    Ok(())
}

fn main() -> ExitCode {
    if let Err(error) = run() {
        eprintln!("viu: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
