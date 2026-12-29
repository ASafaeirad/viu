use crate::{Dialog, Viewer, photo};
use gpui::{
    Context, Div, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, PinchEvent,
    ScrollDelta, ScrollWheelEvent, Window, div, img, prelude::*, px, rgb, rgba,
};
use viu_core::{Frame, NOTCH, Zoom, render_svg, svg_target};

impl Viewer {
    fn request_svg(&mut self, target: (u32, u32), cx: &mut Context<Self>) {
        let Some(Ok(photo)) = &self.shown else { return };
        let Some(tree) = photo.svg.clone() else {
            return;
        };
        if self.svg.as_ref().is_some_and(|(size, _)| *size == target) {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            let pixels = cx
                .background_spawn(async move { render_svg(&tree, target).map(photo::still) })
                .await;
            if let Some(texture) = pixels {
                this.update(cx, |viewer, cx| {
                    if let Some(Ok(photo)) = &mut viewer.shown {
                        cx.drop_image(std::mem::replace(&mut photo.image, texture), None);
                        cx.notify();
                    }
                })
                .ok();
            }
        });
        self.svg = Some((target, task));
    }

    fn stage(&mut self, window: &Window, cx: &mut Context<Self>) -> Div {
        let mut stage = div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_center();
        let photo = match &self.shown {
            Some(Ok(photo)) => photo,
            Some(Err(message)) => return stage.child(format!("Could not open image — {message}")),
            None => return stage.child("Loading…"),
        };
        let viewport = window.viewport_size();
        let (width, height) = (f32::from(viewport.width), f32::from(viewport.height));
        let scale = window.scale_factor();
        let frame = Frame::new((width, height), photo.dimensions, self.mode, scale);
        let (w, h) = frame.size(&self.zoom);
        let (x, y) = frame.pan(&self.zoom);
        // The clamped pan keeps an opaque zoomed photo over the whole
        // viewport once both dimensions cover it.
        if let Some(bg) = &photo.backdrop
            && (!photo.opaque || w < width || h < height)
        {
            stage = stage
                .child(
                    img(bg.clone())
                        .absolute()
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
                .child(div().absolute().inset_0().bg(rgba(0x00000066)));
        }
        let image = img(photo.texture_at(w * scale, h * scale))
            .object_fit(ObjectFit::Fill)
            .id("photo")
            .absolute()
            .w(px(w))
            .h(px(h))
            .left(px((width - w) / 2. + x))
            .top(px((height - h) / 2. + y));
        self.request_svg(svg_target(w * scale, h * scale), cx);
        stage
            .child(image)
            .on_scroll_wheel(cx.listener(move |s, ev: &ScrollWheelEvent, _, cx| {
                let ratio = match ev.delta {
                    ScrollDelta::Lines(lines) => NOTCH.powf(lines.y),
                    ScrollDelta::Pixels(delta) => (f32::from(delta.y) / 500.).exp(),
                };
                s.zoom.offset = frame.pan(&s.zoom);
                s.zoom.by(
                    ratio,
                    frame.centered(ev.position.x.into(), ev.position.y.into()),
                );
                s.wake(cx);
                cx.notify();
            }))
            .on_pinch(cx.listener(move |s, ev: &PinchEvent, _, cx| {
                s.zoom.offset = frame.pan(&s.zoom);
                s.zoom.by(
                    1. + ev.delta,
                    frame.centered(ev.position.x.into(), ev.position.y.into()),
                );
                s.wake(cx);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, ev: &MouseDownEvent, _, cx| {
                    let (x, y) = (ev.position.x.into(), ev.position.y.into());
                    if ev.click_count == 2 {
                        if s.zoom.factor > 1. {
                            s.zoom = Zoom::default();
                        } else {
                            s.zoom.to(2., frame.centered(x, y));
                        }
                    } else {
                        s.zoom.grabbed = Some((x, y));
                    }
                    s.wake(cx);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |s, ev: &MouseMoveEvent, _, cx| {
                if ev.pressed_button == Some(MouseButton::Left)
                    && let Some((x, y)) = s.zoom.grabbed
                {
                    let pos = (f32::from(ev.position.x), f32::from(ev.position.y));
                    let (dx, dy) = frame.pan(&s.zoom);
                    s.zoom.offset = (dx + pos.0 - x, dy + pos.1 - y);
                    s.zoom.grabbed = Some(pos);
                    cx.notify();
                } else {
                    s.zoom.grabbed = None;
                }
            }))
    }

    fn strip(&mut self, count: usize, cx: &mut Context<Self>) -> Div {
        let current = self.gallery.index();
        let end = self.gallery.len() - count;
        let start = self
            .strip_start
            .unwrap_or_else(|| current.saturating_sub(count / 2))
            .min(end);
        let mut strip = div().flex().gap(px(6.)).on_scroll_wheel(cx.listener(
            move |s, ev: &ScrollWheelEvent, _, cx| {
                let delta = ev.delta.pixel_delta(px(30.));
                let step = f32::from(delta.x + delta.y).signum() as isize;
                s.strip_start = Some(start.saturating_add_signed(-step).min(end));
                s.peek = None;
                cx.notify();
            },
        ));
        for index in start..start + count {
            let id = self.gallery.id(index);
            if self.thumbnail.is_none() && !self.thumbs.contains_key(&id) && index != current {
                let pending = self.loader.thumbnail(self.gallery.path(index).to_owned());
                self.thumbnail = Some(cx.spawn(async move |this, cx| {
                    let thumb = pending.await.unwrap_or_default();
                    this.update(cx, |s, cx| {
                        s.thumbs.entry(id).or_insert(thumb);
                        s.thumbnail = None;
                        cx.notify();
                    })
                    .ok();
                }));
            }
            let cell = div()
                .id(("thumb", id))
                .size(px(44.))
                .rounded_lg()
                .overflow_hidden()
                .cursor_pointer()
                .bg(rgba(0xffffff20))
                .border_2()
                .border_color(if current == index {
                    rgba(0xffffffff)
                } else {
                    rgba(0)
                })
                .on_hover(cx.listener(move |s, inside: &bool, _, cx| {
                    if *inside {
                        s.peek = Some(index);
                    } else if s.peek == Some(index) {
                        s.peek = None;
                    }
                    cx.notify();
                }))
                .on_click(cx.listener(move |s, _, window, cx| s.select(index, window, cx)));
            strip = strip.child(match self.thumbs.get(&id) {
                Some(Some(t)) => {
                    cell.child(img(t.clone()).size_full().object_fit(ObjectFit::Cover))
                }
                _ => cell,
            });
        }
        strip
    }

    fn dialog(&self, dialog: &Dialog, cx: &Context<Self>) -> impl IntoElement {
        let (title, message, delete) = match dialog {
            Dialog::Confirm { delete_selected } => (
                format!("Delete {}?", self.gallery.filename()),
                "This permanently removes the file.".to_owned(),
                *delete_selected,
            ),
            Dialog::Failed(error) => ("Could not delete image".into(), error.clone(), false),
        };
        let button = |label: &'static str, destructive: bool| {
            div()
                .id(label)
                .px_4()
                .py_2()
                .rounded_lg()
                .cursor_pointer()
                .bg(if destructive {
                    rgb(0xb22f40)
                } else {
                    rgb(0x383940)
                })
                .border_1()
                .border_color(if delete == destructive {
                    rgba(0xffffffff)
                } else {
                    rgba(0)
                })
                .hover(|style| style.border_color(rgb(0xffffff)))
                .on_click(cx.listener(move |s, _, window, cx| s.answer(destructive, window, cx)))
                .child(label)
        };
        let confirm = matches!(dialog, Dialog::Confirm { .. });
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x00000066))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(360.))
                    .bg(rgb(0x1e1f24))
                    .rounded_xl()
                    .shadow_lg()
                    .p_5()
                    .child(div().truncate().child(title))
                    .child(
                        div()
                            .mt_1()
                            .text_sm()
                            .text_color(rgb(0xc0c1ca))
                            .child(message),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .mt_4()
                            .text_sm()
                            .child(button(if confirm { "Cancel" } else { "OK" }, false))
                            .when(confirm, |row| row.child(button("Delete", true))),
                    ),
            )
    }

    fn toolbar(&mut self, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let room = (width - 356.).max(0.);
        let info = room.min(150.);
        let count = (((room - info) / 50.) as usize).min(self.gallery.len());
        let index = self.peek.unwrap_or(self.gallery.index());
        let strip = self.strip(count, cx);
        let button = |key: &'static str, label: String, width: f32| {
            div()
                .id(key)
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .w(px(width))
                .h(px(42.))
                .rounded_lg()
                .hover(|s| s.bg(rgba(0xffffff24)))
                .on_click(cx.listener(move |s, _, window, cx| s.command(key, window, cx)))
                .child(label)
        };
        let mode = if self.zoom.factor > 1. { "0" } else { "f" };
        div()
            .id("toolbar")
            .occlude()
            .absolute()
            .bottom(px(24.))
            .flex()
            .items_center()
            .bg(rgba(0x141519e8))
            .border_1()
            .border_color(rgba(0xffffff28))
            .rounded(px(20.))
            .shadow_lg()
            .h(px(64.))
            .px(px(12.))
            .text_size(px(14.))
            .on_hover(cx.listener(|s, inside: &bool, _, cx| {
                s.hovering = *inside;
                s.wake(cx);
            }))
            .child(
                div()
                    .w(px(info))
                    .overflow_hidden()
                    .child(
                        div()
                            .truncate()
                            .child(self.gallery.name(index).into_owned()),
                    )
                    .child(
                        div()
                            .text_color(rgb(0xb9bbc2))
                            .text_size(px(12.))
                            .child(format!("{} / {}", index + 1, self.gallery.len())),
                    ),
            )
            .child(button("left", "❮".into(), 36.))
            .child(strip)
            .child(button("right", "❯".into(), 36.))
            .child(div().w(px(1.)).h(px(22.)).mx(px(6.)).bg(rgba(0xffffff40)))
            .child(button("-", "−".into(), 36.))
            .child(button(mode, self.zoom.label(self.mode), 54.))
            .child(button("+", "+".into(), 36.))
            .child(button("delete", "Delete".into(), 60.))
    }
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .flex()
            .justify_center()
            .overflow_hidden()
            .bg(rgb(0x111215))
            .text_color(rgb(0xffffff))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|s, ev: &KeyDownEvent, window, cx| {
                s.command(&ev.keystroke.key, window, cx)
            }))
            .on_mouse_move(cx.listener(|s, _, _, cx| s.wake(cx)))
            .child(self.stage(window, cx))
            .when(self.controls && self.dialog.is_none(), |root| {
                root.child(self.toolbar(window.viewport_size().width.into(), cx))
            })
            .when_some(self.dialog.as_ref(), |root, dialog| {
                root.child(self.dialog(dialog, cx))
            })
    }
}
