#![forbid(unsafe_code)]

mod photo;
mod ui;

use std::{collections::HashMap, path::PathBuf, time::Duration};

use gpui::{
    App, Bounds, Context, FocusHandle, PathPromptOptions, QuitMode, Task, Window, WindowBounds,
    WindowOptions, prelude::*, px, size,
};
use photo::{Photo, Texture};
use viu_core::{Gallery, Zoom, ZoomMode, zoom_path};

enum Dialog {
    Confirm { delete_selected: bool },
    Failed(String),
}

struct Viewer {
    dialog: Option<Dialog>,
    focus: FocusHandle,
    gallery: Gallery,
    shown: Option<Result<Photo, String>>,
    loading: Option<Task<()>>,
    svg: Option<((u32, u32), Task<()>)>,
    thumbs: HashMap<usize, Option<Texture>>,
    thumbnail: Option<Task<()>>,
    peek: Option<usize>,
    strip_start: Option<usize>,
    zoom: Zoom,
    mode: ZoomMode,
    controls: bool,
    hovering: bool,
    hide: Option<Task<()>>,
}

impl Viewer {
    fn new(gallery: Gallery, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut viewer = Self {
            dialog: None,
            focus,
            gallery,
            shown: None,
            loading: None,
            svg: None,
            thumbs: HashMap::new(),
            thumbnail: None,
            peek: None,
            strip_start: None,
            zoom: Zoom::default(),
            mode: ZoomMode::load(zoom_path().as_deref()),
            controls: true,
            hovering: false,
            hide: None,
        };
        viewer.load(window, cx);
        viewer
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        if !self.controls {
            self.controls = true;
            cx.notify();
        }
        self.hide = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            this.update(cx, |viewer, cx| {
                if !viewer.hovering {
                    viewer.controls = false;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn clear(&mut self, mut window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.svg = None;
        if let Some(Ok(photo)) = self.shown.take() {
            cx.drop_image(photo.image, window.as_deref_mut());
            if let Some(bg) = photo.backdrop {
                cx.drop_image(bg, window);
            }
        }
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.peek = None;
        self.strip_start = None;
        window.set_window_title(&format!("{} — Viu (GPUI)", self.gallery.filename()));
        let path = self.gallery.current().to_owned();
        let id = self.gallery.id(self.gallery.index());
        // Replacing the task cancels delivery from any previous selection.
        self.loading = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { photo::load(&path).map_err(|e| e.to_string()) })
                .await;
            this.update(cx, |viewer, cx| {
                viewer.clear(None, cx);
                viewer.zoom = Zoom::default();
                viewer.shown = Some(result.map(|(photo, thumb)| {
                    viewer.thumbs.entry(id).or_insert(thumb);
                    photo
                }));
                viewer.loading = None;
                viewer.wake(cx);
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index != self.gallery.index() {
            self.gallery.select(index);
            self.load(window, cx);
        }
        self.wake(cx);
    }

    fn answer(&mut self, confirm: bool, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.dialog.take(), Some(Dialog::Confirm { .. })) && confirm {
            let id = self.gallery.id(self.gallery.index());
            match self.gallery.delete_current() {
                Ok(false) => cx.quit(),
                Ok(true) => {
                    self.clear(Some(window), cx);
                    if let Some(Some(texture)) = self.thumbs.remove(&id) {
                        cx.drop_image(texture, Some(window));
                    }
                    self.load(window, cx);
                }
                Err(error) => self.dialog = Some(Dialog::Failed(error.to_string())),
            }
        }
        self.wake(cx);
        cx.notify();
    }

    fn command(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = &mut self.dialog {
            match (key, dialog) {
                ("escape", _) => self.answer(false, window, cx),
                ("enter" | "space", dialog) => {
                    let delete = matches!(
                        dialog,
                        Dialog::Confirm {
                            delete_selected: true
                        }
                    );
                    self.answer(delete, window, cx);
                }
                ("left" | "right" | "tab", Dialog::Confirm { delete_selected }) => {
                    *delete_selected = key == "right" || (key == "tab" && !*delete_selected);
                    cx.notify();
                }
                _ => {}
            }
            return;
        }
        match key {
            "escape" | "q" => cx.quit(),
            "left" | "up" => self.select(self.gallery.neighbor(-1), window, cx),
            "right" | "down" => self.select(self.gallery.neighbor(1), window, cx),
            "delete" if self.loading.is_none() && self.shown.is_some() => {
                self.dialog = Some(Dialog::Confirm {
                    delete_selected: false,
                });
                self.peek = None;
                self.hovering = false;
            }
            "+" | "=" => self.zoom.step_in(),
            "-" => self.zoom.step_out(),
            "0" => self.zoom = Zoom::default(),
            "f" => {
                self.mode.toggle(zoom_path().as_deref());
                self.zoom = Zoom::default();
            }
            _ => return,
        }
        self.wake(cx);
        cx.notify();
    }
}

fn open(path: PathBuf, cx: &mut App) {
    let gallery = match Gallery::open(&path) {
        Ok(gallery) => gallery,
        Err(e) => {
            eprintln!("viu-gpui: {}: {e}", path.display());
            cx.quit();
            return;
        }
    };
    let bounds = Bounds::centered(None, size(px(1040.), px(740.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(400.), px(240.))),
        app_id: Some("viu-gpui".into()),
        ..Default::default()
    };
    if let Err(e) = cx.open_window(options, |window, cx| {
        cx.new(|cx| Viewer::new(gallery, window, cx))
    }) {
        eprintln!("viu-gpui: {e:#}");
        cx.quit();
    }
    cx.activate(true);
}

fn main() {
    viu_core::register_image_decoding_hook();
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx| {
            if let Some(path) = std::env::args_os().nth(1) {
                open(path.into(), cx);
                return;
            }
            let paths = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Open image".into()),
            });
            cx.spawn(async move |cx| {
                let result = paths.await;
                cx.update(|cx| match result {
                    Ok(Ok(Some(mut paths))) if !paths.is_empty() => open(paths.remove(0), cx),
                    Ok(Err(e)) => {
                        eprintln!("viu-gpui: {e}");
                        cx.quit();
                    }
                    _ => cx.quit(),
                });
            })
            .detach();
        });
}
