#![forbid(unsafe_code)]

mod images;
#[cfg(test)]
mod tests;
mod thumbs;
mod ui;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::{env, fs};

use images::Gallery;
use rune::{AppSpec, FileDialogOptions, FileDialogs, Key, KeyEvent, Latest, Pixels, Tx, WakeKey};
use thumbs::Thumbs;

const HIDE_CONTROLS: WakeKey = WakeKey::new(1);
const HIDE_AFTER: f64 = 2.0;

const INITIAL_SIZE: (f32, f32) = (1040.0, 740.0);
const BACKDROP_INSET: f32 = 90.0;

struct Loaded {
    image: images::Image,
    thumb: Option<Pixels>,
    backdrop: Option<Pixels>,
}

impl Loaded {
    fn new(image: images::Image) -> Self {
        let thumb = images::thumbnail(&image.pixels);
        let backdrop = thumb.as_ref().and_then(|thumb| {
            let size = (
                INITIAL_SIZE.0 + 2.0 * BACKDROP_INSET,
                INITIAL_SIZE.1 + 2.0 * BACKDROP_INSET,
            );
            images::blurred_backdrop(thumb, size)
        });
        Self {
            image,
            thumb,
            backdrop,
        }
    }
}

type Decoded = Result<Loaded, String>;

struct Shown {
    index: usize,
    image: Result<images::Image, String>,
    backdrop: Option<Pixels>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ZoomMode {
    Auto,
    Fit,
}

fn zoom_path() -> Option<PathBuf> {
    let state = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::home_dir().map(|home| home.join(".local/state")))?;
    Some(state.join("viu/zoom"))
}

impl ZoomMode {
    fn load(path: Option<&Path>) -> Self {
        match path
            .and_then(|path| fs::read_to_string(path).ok())
            .as_deref()
            .map(str::trim)
        {
            Some("Fit") => Self::Fit,
            _ => Self::Auto,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Fit => "Fit",
        }
    }
}

enum DeleteDialog {
    Confirm,
    Failed(String),
}

struct Viewer {
    deletion: Option<DeleteDialog>,
    gallery: Gallery,
    loader: Latest<Decoded>,
    svg_render: Latest<Option<Pixels>>,
    /// The image on screen. It stays until the selected one has decoded.
    shown: Option<Shown>,
    thumbs: Thumbs,
    zoom: ui::Zoom,
    mode: ZoomMode,
    mode_path: Option<PathBuf>,
    controls: Controls,
    /// The thumbnail under the pointer, whose name replaces the current one.
    peek: Option<usize>,
    /// How far the filmstrip is scrolled from centering the selected image.
    strip_scroll: f32,
}

struct Controls {
    visible: bool,
    hovered: bool,
    focused: bool,
    hide_at: Option<f64>,
}

impl Viewer {
    fn new(gallery: Gallery, mode_path: Option<PathBuf>) -> Self {
        Self {
            gallery,
            deletion: None,
            loader: Latest::default(),
            svg_render: Latest::default(),
            shown: None,
            thumbs: Thumbs::default(),
            zoom: ui::Zoom::default(),
            mode: ZoomMode::load(mode_path.as_deref()),
            mode_path,
            controls: Controls {
                visible: true,
                hovered: false,
                focused: false,
                hide_at: None,
            },
            peek: None,
            strip_scroll: 0.0,
        }
    }

    fn toggle_mode(&mut self) {
        self.zoom = ui::Zoom::default();
        self.mode = match self.mode {
            ZoomMode::Auto => ZoomMode::Fit,
            ZoomMode::Fit => ZoomMode::Auto,
        };
        if let Some(path) = &self.mode_path
            && let Some(parent) = path.parent()
            && let Err(error) =
                fs::create_dir_all(parent).and_then(|_| fs::write(path, self.mode.label()))
        {
            eprintln!("viu: {}: {error}", path.display());
        }
    }

    fn title(&self) -> String {
        format!("{} — Viu", self.gallery.filename())
    }

    fn load(&mut self) {
        self.loader
            .request(self.gallery.current().to_owned(), |path| {
                let image = images::decode(&path).map_err(|error| error.to_string())?;
                Ok(Loaded::new(image))
            });
    }

    fn receive(&mut self, decoded: Decoded, tx: &mut Tx) {
        let index = self.gallery.index();
        self.svg_render.cancel();
        let (image, backdrop) = match decoded {
            Ok(loaded) => {
                self.thumbs.insert(self.gallery.id(index), loaded.thumb);
                (Ok(loaded.image), loaded.backdrop)
            }
            Err(error) => (Err(error), None),
        };
        if let Err(error) = &image {
            eprintln!("viu: {}: {error}", self.gallery.current().display());
        }
        self.zoom = ui::Zoom::default();
        if self
            .shown
            .replace(Shown {
                index,
                image,
                backdrop,
            })
            .is_some()
        {
            tx.animated();
        } else {
            self.wake(tx);
        }
    }

    fn select(&mut self, index: usize, tx: &mut Tx) {
        self.peek = None;
        self.strip_scroll = 0.0;
        if index != self.gallery.index() {
            self.gallery.select(index);
            tx.set_title(self.title());
            self.load();
        }
    }

    fn navigate(&mut self, step: isize, tx: &mut Tx) {
        self.select(self.gallery.neighbor(step), tx);
    }

    /// Shows the controls and pointer, and restarts the countdown that hides them.
    fn wake(&mut self, tx: &mut Tx) {
        self.controls.visible = true;
        let hide_at = tx.clock() + HIDE_AFTER;
        self.controls.hide_at = Some(hide_at);
        tx.wake_at_key(HIDE_CONTROLS, hide_at);
    }

    fn poll(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let mut changed = self.thumbs.take();
        if let Some(decoded) = self.loader.take() {
            self.receive(decoded, tx);
            changed = true;
        }
        if let Some(Some(pixels)) = self.svg_render.take()
            && let Some(Shown {
                image: Ok(image), ..
            }) = &mut self.shown
        {
            image.pixels = pixels;
            changed = true;
        }
        if self.controls.hide_at.is_some_and(|at| clock >= at) {
            self.controls.hide_at = None;
            if !self.controls.hovered && !self.controls.focused {
                self.controls.visible = false;
                tx.animated();
                changed = true;
            }
        }
        changed
    }

    fn can_delete(&self) -> bool {
        self.shown
            .as_ref()
            .is_some_and(|shown| shown.index == self.gallery.index())
    }

    fn prompt_delete(&mut self, tx: &mut Tx) {
        if self.can_delete() {
            self.peek = None;
            self.deletion = Some(DeleteDialog::Confirm);
            tx.focus("confirm-delete", true);
            self.wake(tx);
        }
    }

    fn dismiss_delete(&mut self, tx: &mut Tx) {
        self.deletion = None;
        // The toolbar was gone while the prompt was up, so it never saw the pointer leave.
        self.controls.hovered = false;
        self.wake(tx);
    }

    fn confirm_delete(&mut self, tx: &mut Tx) {
        if !matches!(self.deletion, Some(DeleteDialog::Confirm)) || !self.can_delete() {
            return;
        }
        self.dismiss_delete(tx);
        match self.gallery.delete_current() {
            Err(error) => {
                self.deletion = Some(DeleteDialog::Failed(error.to_string()));
                tx.focus("cancel", true);
            }
            Ok(false) => tx.quit(),
            Ok(true) => {
                self.shown = None;
                self.svg_render.cancel();
                self.strip_scroll = 0.0;
                tx.set_title(self.title());
                self.load();
            }
        }
    }

    fn on_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.deletion.is_some() {
            match &event.key {
                Key::Escape => self.dismiss_delete(tx),
                Key::Left => tx.focus("cancel", true),
                Key::Right if matches!(self.deletion, Some(DeleteDialog::Confirm)) => {
                    tx.focus("confirm-delete", true)
                }
                Key::Tab | Key::Enter | Key::Text(_) => return false,
                _ => {}
            }
            return true;
        }
        let handled = match &event.key {
            Key::Delete => {
                self.prompt_delete(tx);
                true
            }
            Key::Left | Key::Up => {
                self.navigate(-1, tx);
                true
            }
            Key::Right | Key::Down => {
                self.navigate(1, tx);
                true
            }
            Key::Escape => {
                tx.quit();
                true
            }
            Key::Command(c) => self.shortcut(*c, tx),
            Key::Text(s) => s.parse().is_ok_and(|c| self.shortcut(c, tx)),
            _ => false,
        };
        if handled {
            self.wake(tx);
        }
        handled
    }

    fn shortcut(&mut self, key: char, tx: &mut Tx) -> bool {
        match key {
            'q' | 'Q' => tx.quit(),
            'f' | 'F' => self.toggle_mode(),
            '+' | '=' => self.zoom.step_in(),
            '-' => self.zoom.step_out(),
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
    let viewer = Viewer::new(gallery, zoom_path());
    AppSpec {
        min_size: Some((400.0, 240.0)),
        setup: Some(|viewer: &mut Viewer, waker| {
            viewer.loader.set_waker(waker.clone());
            viewer.svg_render.set_waker(waker.clone());
            viewer.thumbs.start(waker);
            viewer.load();
        }),
        poll: Some(Viewer::poll),
        ..AppSpec::without_init(viewer.title(), INITIAL_SIZE, ui::view)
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
