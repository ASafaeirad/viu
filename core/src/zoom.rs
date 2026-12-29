use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ZoomMode {
    Auto,
    Fit,
}

pub fn zoom_path() -> Option<PathBuf> {
    let state = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::home_dir().map(|home| home.join(".local/state")))?;
    Some(state.join("viu/zoom"))
}

impl ZoomMode {
    pub fn toggle(&mut self, mode_path: Option<&Path>) {
        *self = match *self {
            ZoomMode::Auto => ZoomMode::Fit,
            ZoomMode::Fit => ZoomMode::Auto,
        };
        if let Some(path) = mode_path
            && let Some(parent) = path.parent()
            && let Err(error) =
                fs::create_dir_all(parent).and_then(|_| fs::write(path, self.label()))
        {
            eprintln!("viu: {}: {error}", path.display());
        }
    }

    pub fn load(path: Option<&Path>) -> Self {
        match path
            .and_then(|path| fs::read_to_string(path).ok())
            .as_deref()
            .map(str::trim)
        {
            Some("Fit") => Self::Fit,
            _ => Self::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Fit => "Fit",
        }
    }
}

pub const ZOOM_STOPS: [f32; 6] = [1.0, 1.25, 1.5, 2.0, 3.0, 4.0];
pub const MIN_ZOOM: f32 = ZOOM_STOPS[0];
pub const MAX_ZOOM: f32 = ZOOM_STOPS[ZOOM_STOPS.len() - 1];
/// Zoom per wheel notch.
pub const NOTCH: f32 = 1.25;

type Point = (f32, f32);

/// Zoom relative to the selected mode’s image size, and how far its center sits from the window's.
#[derive(Clone, Copy)]
pub struct Zoom {
    pub factor: f32,
    pub offset: Point,
    pub grabbed: Option<Point>,
}

impl Default for Zoom {
    fn default() -> Self {
        Self {
            factor: MIN_ZOOM,
            offset: (0.0, 0.0),
            grabbed: None,
        }
    }
}

impl Zoom {
    pub fn step_in(&mut self) {
        let stop = ZOOM_STOPS.into_iter().find(|stop| *stop > self.factor);
        self.to(stop.unwrap_or(MAX_ZOOM), (0.0, 0.0));
    }

    pub fn step_out(&mut self) {
        let stop = ZOOM_STOPS.into_iter().rfind(|stop| *stop < self.factor);
        self.to(stop.unwrap_or(MIN_ZOOM), (0.0, 0.0));
    }

    // Keep the point under the pointer still as the image grows.
    pub fn to(&mut self, factor: f32, (x, y): Point) {
        let factor = factor.clamp(MIN_ZOOM, MAX_ZOOM);
        let change = factor / self.factor;
        self.offset = if factor <= MIN_ZOOM {
            (0.0, 0.0)
        } else {
            (
                x + (self.offset.0 - x) * change,
                y + (self.offset.1 - y) * change,
            )
        };
        self.factor = factor;
    }

    pub fn by(&mut self, ratio: f32, at: Point) {
        let factor = self.factor * ratio;
        // Zooming out settles on the starting size instead of stopping just short of it.
        let factor = if ratio < 1.0 && factor < 1.03 {
            MIN_ZOOM
        } else {
            factor
        };
        self.to(factor, at);
    }

    pub fn label(&self, mode: ZoomMode) -> String {
        if self.factor <= MIN_ZOOM {
            mode.label().into()
        } else {
            format!("{:.0}%", self.factor * 100.0)
        }
    }
}

/// The window and the image's starting size inside it.
#[derive(Clone, Copy)]
pub struct Frame {
    pub window: Point,
    base: Point,
}

impl Frame {
    pub fn new(window: Point, (w, h): Point, mode: ZoomMode, display_scale: f32) -> Self {
        let scale = (window.0 / w).min(window.1 / h);
        let scale = match mode {
            ZoomMode::Auto => scale.min(1.0 / display_scale),
            ZoomMode::Fit => scale,
        };
        Self {
            window,
            base: (w * scale, h * scale),
        }
    }

    pub fn size(&self, zoom: &Zoom) -> Point {
        (self.base.0 * zoom.factor, self.base.1 * zoom.factor)
    }

    /// `zoom`'s offset, kept from pulling an edge of the image inside the window.
    pub fn pan(&self, zoom: &Zoom) -> Point {
        let clamp = |offset: f32, base: f32, window: f32| {
            let reach = ((base * zoom.factor - window) / 2.0).max(0.0);
            offset.clamp(-reach, reach)
        };
        (
            clamp(zoom.offset.0, self.base.0, self.window.0),
            clamp(zoom.offset.1, self.base.1, self.window.1),
        )
    }

    pub fn centered(&self, x: f32, y: f32) -> Point {
        (x - self.window.0 / 2.0, y - self.window.1 / 2.0)
    }
}
