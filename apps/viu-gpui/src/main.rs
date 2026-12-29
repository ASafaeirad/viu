#![forbid(unsafe_code)]

mod loader;
mod photo;
mod ui;

use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};

use futures_channel::oneshot;
use gpui::{
    App, Bounds, Context, FocusHandle, PathPromptOptions, QuitMode, Task, Window, WindowBounds,
    WindowOptions, prelude::*, px, size,
};
use loader::{Loaded, Loader};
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
    loader: Loader,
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
    hide_at: Instant,
}

impl Viewer {
    fn new(
        gallery: Gallery,
        loader: Loader,
        first: oneshot::Receiver<Loaded>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut viewer = Self {
            dialog: None,
            focus,
            gallery,
            shown: None,
            loader,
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
            hide_at: Instant::now(),
        };
        viewer.show(first, window, cx);
        viewer
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        if !self.controls {
            self.controls = true;
            cx.notify();
        }
        // A drag can deliver hundreds of events per second. Keep one timer
        // and extend its deadline instead of spawning a task for every event.
        self.hide_at = Instant::now() + Duration::from_secs(2);
        if self.hide.is_some() {
            return;
        }
        let mut deadline = self.hide_at;
        self.hide = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(deadline.saturating_duration_since(Instant::now()))
                    .await;
                let next = this.update(cx, |viewer, cx| {
                    if viewer.hide_at > Instant::now() {
                        return Some(viewer.hide_at);
                    }
                    viewer.hide = None;
                    if !viewer.hovering {
                        viewer.controls = false;
                        cx.notify();
                    }
                    None
                });
                let Ok(Some(next)) = next else { break };
                deadline = next;
            }
        }));
    }

    fn clear(&mut self, window: &mut Window) {
        self.svg = None;
        if let Some(Ok(photo)) = self.shown.take() {
            let _ = window.drop_image(photo.image);
            if let Some(overview) = photo.overview {
                let _ = window.drop_image(overview);
            }
            if let Some(bg) = photo.backdrop {
                let _ = window.drop_image(bg);
            }
        }
    }

    fn show(
        &mut self,
        mut pending: oneshot::Receiver<Loaded>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.peek = None;
        self.strip_start = None;
        window.set_window_title(&format!("{} — Viu (GPUI)", self.gallery.filename()));
        // A fast decode may have finished while GPUI opened the window.
        if let Ok(Some(result)) = pending.try_recv() {
            self.receive(result, window, cx);
            return;
        }
        // Dropping the previous task cancels delivery for stale selections.
        self.loading = Some(cx.spawn_in(window, async move |this, cx| {
            let result = pending
                .await
                .unwrap_or_else(|_| Err("Image worker stopped".into()));
            this.update_in(cx, |viewer, window, cx| viewer.receive(result, window, cx))
                .ok();
        }));
        cx.notify();
    }

    fn receive(&mut self, result: Loaded, window: &mut Window, cx: &mut Context<Self>) {
        self.clear(window);
        self.zoom = Zoom::default();
        self.shown = Some(result.map(|(photo, thumb)| {
            let id = self.gallery.id(self.gallery.index());
            if let Some(new) = thumb {
                self.update_thumb(id, new, window);
            }
            photo
        }));
        self.loading = None;
        self.wake(cx);
        cx.notify();
    }

    fn update_thumb(&mut self, id: usize, new: Texture, window: &mut Window) {
        let entry = self.thumbs.entry(id).or_default();
        // Keep the existing atlas tile unless the file changed on disk.
        if entry
            .as_ref()
            .is_some_and(|old| old.size(0) == new.size(0) && old.as_bytes(0) == new.as_bytes(0))
        {
            return;
        }
        if let Some(old) = entry.replace(new) {
            let _ = window.drop_image(old);
        }
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index != self.gallery.index() {
            let direction = if index == self.gallery.neighbor(-1) {
                -1
            } else {
                1
            };
            self.gallery.select(index);
            let pending = self.loader.load(&self.gallery, direction);
            self.show(pending, window, cx);
        }
        self.wake(cx);
    }

    fn answer(&mut self, confirm: bool, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.dialog.take(), Some(Dialog::Confirm { .. })) && confirm {
            let id = self.gallery.id(self.gallery.index());
            match self.gallery.delete_current() {
                Ok(false) => cx.quit(),
                Ok(true) => {
                    self.clear(window);
                    if let Some(Some(texture)) = self.thumbs.remove(&id) {
                        cx.drop_image(texture, Some(window));
                    }
                    let pending = self.loader.load(&self.gallery, 1);
                    self.show(pending, window, cx);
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
    let loader = Loader::new();
    let first = loader.load(&gallery, 1);
    let bounds = Bounds::centered(None, size(px(1040.), px(740.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(400.), px(240.))),
        app_id: Some("viu-gpui".into()),
        ..Default::default()
    };
    if let Err(e) = cx.open_window(options, |window, cx| {
        cx.new(|cx| Viewer::new(gallery, loader, first, window, cx))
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
