use rune::tok::TextStyle;
use rune::{
    BackdropBlur, Color, Cursor, Curve, Cx, Easing, Edge, El, Icon, Phase, Pixels, Shadow, Spring,
    SurfaceFit, Transition, Tx, col, el, icon, row, text,
};

use crate::{Shown, Viewer, ZoomMode, images};

const INSET: f32 = 24.0;
const BAR_HEIGHT: f32 = 64.0;
const BAR_START: f32 = 20.0;
const BAR_END: f32 = 8.0;
const BUTTON: f32 = 44.0;
const READOUT: f32 = 54.0;
const SEPARATOR: f32 = 13.0;
const INFO: f32 = 150.0;
const INFO_GAP: f32 = 6.0;
const THUMB: f32 = 44.0;
const THUMB_GAP: f32 = 8.0;
const STRIP_PADDING: f32 = 4.0;
const STRIP_HEIGHT: f32 = 56.0;
/// Everything in the bar except the file name and the filmstrip.
const BAR_FIXED: f32 = BAR_START + INFO_GAP + 5.0 * BUTTON + SEPARATOR + READOUT + BAR_END;

const ZOOM_STOPS: [f32; 6] = [1.0, 1.25, 1.5, 2.0, 3.0, 4.0];
const MIN_ZOOM: f32 = ZOOM_STOPS[0];
const MAX_ZOOM: f32 = ZOOM_STOPS[ZOOM_STOPS.len() - 1];
/// Zoom per wheel notch.
const NOTCH: f32 = 1.25;

const NAME: TextStyle = TextStyle::new(14.0, 500.0).lh(20.0);
const COUNT: TextStyle = TextStyle::new(13.0, 500.0).lh(17.0).features("'tnum' 1");
const PERCENT: TextStyle = TextStyle::new(14.0, 500.0).features("'tnum' 1");
const MESSAGE: TextStyle = TextStyle::new(15.0, 500.0);
const DIALOG_TITLE: TextStyle = TextStyle::new(15.0, 600.0).lh(20.0);
const DIALOG_NOTE: TextStyle = TextStyle::new(13.0, 500.0).lh(18.0);
const DIALOG_ACTION: TextStyle = TextStyle::new(14.0, 600.0);

const DIALOG: f32 = 600.0;
/// Below this width the dialog's buttons move under its text.
const DIALOG_ONE_ROW: f32 = 496.0;

type Point = (f32, f32);

/// Zoom relative to the selected mode’s image size, and how far its center sits from the window's.
#[derive(Clone, Copy)]
pub struct Zoom {
    factor: f32,
    offset: Point,
    grabbed: Option<Point>,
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
    fn to(&mut self, factor: f32, (x, y): Point) {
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

    fn by(&mut self, ratio: f32, at: Point) {
        let factor = self.factor * ratio;
        // Zooming out settles on the starting size instead of stopping just short of it.
        let factor = if ratio < 1.0 && factor < 1.03 {
            MIN_ZOOM
        } else {
            factor
        };
        self.to(factor, at);
    }

    fn label(&self, mode: ZoomMode) -> String {
        if self.factor <= MIN_ZOOM {
            mode.label().into()
        } else {
            format!("{:.0}%", self.factor * 100.0)
        }
    }
}

/// The window and the image's starting size inside it.
#[derive(Clone, Copy)]
struct Frame {
    window: Point,
    base: Point,
}

impl Frame {
    fn new(window: Point, (w, h): Point, mode: ZoomMode, display_scale: f32) -> Self {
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

    fn size(&self, zoom: &Zoom) -> Point {
        (self.base.0 * zoom.factor, self.base.1 * zoom.factor)
    }

    /// `zoom`'s offset, kept from pulling an edge of the image inside the window.
    fn pan(&self, zoom: &Zoom) -> Point {
        let clamp = |offset: f32, base: f32, window: f32| {
            let reach = ((base * zoom.factor - window) / 2.0).max(0.0);
            offset.clamp(-reach, reach)
        };
        (
            clamp(zoom.offset.0, self.base.0, self.window.0),
            clamp(zoom.offset.1, self.base.1, self.window.1),
        )
    }

    fn centered(&self, x: f32, y: f32) -> Point {
        (x - self.window.0 / 2.0, y - self.window.1 / 2.0)
    }
}

macro_rules! glyph {
    ($name:ident, $path:literal) => {
        static $name: Icon = Icon {
            name: stringify!($name),
            view: 24.0,
            body: concat!(r#"<path fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" d=""#, $path, r#""/>"#),
        };
    };
}

glyph!(
    DELETE,
    "M4 7h16M9 7V4.5h6V7M6.5 7l.8 12.5h9.4L17.5 7M10 11v5M14 11v5"
);
glyph!(PREV, "M15 5l-7 7 7 7");
glyph!(NEXT, "M9 5l7 7-7 7");
glyph!(MINUS, "M5 12h14");
glyph!(PLUS, "M5 12h14M12 5v14");

fn button(
    key: &'static str,
    label: &'static str,
    width: f32,
    enabled: bool,
    press: fn(&mut Viewer, &mut Tx),
) -> El {
    let control = el()
        .key(key)
        .role("button")
        .label(label)
        .size(width, BUTTON)
        .radius(12.0)
        .center();
    if enabled {
        control
            .focusable(true)
            .cursor(Cursor::Pointer)
            .focus_ring(2.0, -3.0, Color::WHITE)
            .hover_fill(Color::WHITE.alpha(0.15))
            .on_press(press)
    } else {
        control.disabled(true).opacity(0.38)
    }
}

fn icon_button(
    glyph: &'static Icon,
    label: &'static str,
    enabled: bool,
    press: fn(&mut Viewer, &mut Tx),
) -> El {
    button(glyph.name, label, BUTTON, enabled, press).child(icon(glyph, 20.0).color(Color::WHITE))
}

fn filename(name: &str, font: TextStyle) -> El {
    // Keep the extension readable when a long name is cut.
    let (stem, extension) = name.split_at(name.rfind('.').unwrap_or(name.len()));
    row()
        .child(
            text(stem)
                .font(font)
                .color(Color::WHITE)
                .truncate()
                .shrink(),
        )
        .child(text(extension).font(font).color(Color::WHITE))
}

fn info(viewer: &Viewer, width: f32) -> El {
    let index = viewer.gallery.index();
    let name = viewer
        .gallery
        .name(viewer.peek.unwrap_or(index))
        .into_owned();
    col()
        .w(width)
        .mr(INFO_GAP)
        .instant_changes()
        .child(filename(&name, NAME).key("name").w_full().help(name))
        .child(
            text(format!("{} of {}", index + 1, viewer.gallery.len()))
                .font(COUNT)
                .color(Color::srgb(0xdcdcdf)),
        )
}

fn thumb_width(pixels: &Pixels) -> f32 {
    let (w, h) = pixels.size();
    (THUMB * w as f32 / h.max(1) as f32)
        .round()
        .clamp(39.0, 81.0)
}

/// The width of a filmstrip cell. A thumbnail still loading is a square.
fn cell_width(viewer: &Viewer, index: usize) -> f32 {
    viewer
        .thumbs
        .get(viewer.gallery.id(index))
        .map_or(THUMB, thumb_width)
}

fn thumb(viewer: &Viewer, index: usize, visible: bool) -> El {
    let id = viewer.gallery.id(index);
    let current = index == viewer.gallery.index();
    let pixels = viewer.thumbs.get(id);
    let opacity = if current { 1.0 } else { 0.62 };
    let picture = el()
        .w_full()
        .h_full()
        .radius(9.0)
        .group_opacity(opacity, 1.0)
        .group_motion(
            Curve::tween(0.15, Easing::EASE),
            Curve::tween(0.15, Easing::EASE),
        );
    let button = el()
        .key(format!("thumb-{id}"))
        .size(cell_width(viewer, index), THUMB)
        .radius(9.0)
        .role("button")
        .label(format!(
            "Image {}, {}",
            index + 1,
            viewer.gallery.name(index)
        ))
        .focusable(visible)
        .cursor(Cursor::Pointer)
        .hover_group()
        .on_mount(move |s: &mut Viewer, _| {
            let path = s.gallery.path(index).to_owned();
            s.thumbs.request(id, path);
        })
        .on_hover_change(move |s: &mut Viewer, inside, _| {
            if inside {
                s.peek = Some(index);
            }
        })
        .on_press(move |s: &mut Viewer, tx: &mut Tx| s.select(index, tx))
        .child(match pixels {
            Some(pixels) => picture.pixels_fit(pixels, SurfaceFit::Fill),
            None => picture.fill(Color::WHITE.alpha(0.12)),
        })
        // The ring sits above the picture and does not dim with it.
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(9.0)
                .focus_ring(2.0, -3.0, Color::WHITE),
        );
    if current {
        button
            .outline(2.0, 0.0, Color::WHITE)
            .current(rune::Current::True)
    } else {
        button
    }
}

/// Where each filmstrip cell starts, and the strip's full width.
fn strip_layout(viewer: &Viewer) -> (Vec<f32>, f32) {
    let mut x = STRIP_PADDING;
    let starts = (0..viewer.gallery.len())
        .map(|index| {
            let start = x;
            x += cell_width(viewer, index) + THUMB_GAP;
            start
        })
        .collect();
    (starts, x - THUMB_GAP + STRIP_PADDING)
}

fn strip(viewer: &Viewer, starts: &[f32], full: f32, width: f32) -> El {
    let current = viewer.gallery.index();
    let centered = starts[current] + (cell_width(viewer, current) - width) / 2.0;
    let end = (full - width).max(0.0);
    let scroll = (centered + viewer.strip_scroll).clamp(0.0, end);

    // Build a strip's width past each side, so cells are there before they slide in.
    let near = scroll - width..scroll + 2.0 * width;
    let cells = starts
        .iter()
        .enumerate()
        .skip_while(|(_, x)| **x < near.start)
        .take_while(|(_, x)| **x < near.end)
        .map(|(index, x)| {
            let left = x - scroll;
            let visible = left >= 0.0 && left + cell_width(viewer, index) <= width;
            thumb(viewer, index, visible)
                .absolute(*x, (STRIP_HEIGHT - THUMB) / 2.0)
                .transition(Transition::none())
        });
    el().key("strip")
        .size(width, STRIP_HEIGHT)
        .clip_rounded(0.0)
        .hit()
        .on_wheel(move |s: &mut Viewer, ev, tx| {
            let scroll = (scroll - ev.dx - ev.dy).clamp(0.0, end);
            s.strip_scroll = scroll - centered;
            s.wake(tx);
            tx.instant();
            true
        })
        .on_hover_change(|s: &mut Viewer, inside, _| {
            if !inside {
                s.peek = None;
            }
        })
        .child(
            el().key("thumbs")
                .size(full, STRIP_HEIGHT)
                .absolute(-scroll, 0.0)
                .frame_motion(Curve::tween(0.28, Easing::EASE_OUT))
                .children(cells),
        )
}

/// The frosted surface shared by the toolbar and the delete confirmation.
fn glass(surface: El, fill: f32, shadow: f32) -> El {
    surface
        .radius(20.0)
        .backdrop_blur(BackdropBlur::new(22.0).saturate(1.5))
        .fill(Color::srgb(0x141519).alpha(fill))
        .border(1.0, Color::WHITE.alpha(0.14))
        .box_shadow(Shadow {
            y: 10.0,
            blur: 32.0,
            spread: -8.0,
            color: Color::BLACK.alpha(shadow),
            ..Shadow::default()
        })
}

fn bar(viewer: &Viewer, window: f32) -> El {
    // The filmstrip gives up space first, then the file name.
    let room = (window - 2.0 * INSET - BAR_FIXED).max(0.0);
    let info_width = INFO.min((room / 2.0).max(INFO / 2.0)).min(room);
    let (starts, full) = strip_layout(viewer);
    let strip_width = full.min(room - info_width);

    let many = viewer.gallery.len() > 1;
    let zoomable = matches!(&viewer.shown, Some(shown) if shown.image.is_ok());
    let zoom = &viewer.zoom;
    let zoom_action = if zoom.factor > MIN_ZOOM {
        "Reset zoom"
    } else {
        match viewer.mode {
            ZoomMode::Auto => "Fit image to window",
            ZoomMode::Fit => "Use automatic zoom",
        }
    };
    let visible = viewer.controls.visible;
    let fade = if visible { 0.15 } else { 0.45 };
    let bar = glass(row(), 0.7, 0.5)
        .key("controls")
        .h(BAR_HEIGHT)
        .pl(BAR_START)
        .pr(BAR_END)
        .center_y()
        .opacity(if visible { 1.0 } else { 0.0 })
        .opacity_motion(Curve::tween(fade, Easing::EASE))
        .hit()
        .cursor(Cursor::Default)
        .on_hover_change(|s: &mut Viewer, inside, tx| {
            s.controls.hovered = inside;
            s.wake(tx);
        })
        .on_focus_within_change(|s: &mut Viewer, inside, tx| {
            s.controls.focused = inside;
            s.wake(tx);
        })
        .child(info(viewer, info_width))
        .child(icon_button(&PREV, "Previous image", many, |s, tx| {
            s.navigate(-1, tx)
        }))
        .child(strip(viewer, &starts, full, strip_width))
        .child(icon_button(&NEXT, "Next image", many, |s, tx| {
            s.navigate(1, tx)
        }))
        .child(el().size(1.0, 22.0).mx(6.0).fill(Color::WHITE.alpha(0.2)))
        .child(icon_button(
            &MINUS,
            "Zoom out",
            zoomable && zoom.factor > MIN_ZOOM,
            |s, _| s.zoom.step_out(),
        ))
        .child(
            button("fit", zoom_action, READOUT, zoomable, |s, _| {
                if s.zoom.factor > MIN_ZOOM {
                    s.zoom = Zoom::default();
                } else {
                    s.toggle_mode();
                }
            })
            .child(
                text(zoom.label(viewer.mode))
                    .font(PERCENT)
                    .color(Color::WHITE),
            ),
        )
        .child(icon_button(
            &PLUS,
            "Zoom in",
            zoomable && zoom.factor < MAX_ZOOM,
            |s, _| s.zoom.step_in(),
        ))
        .child(icon_button(
            &DELETE,
            "Delete image",
            viewer.can_delete(),
            Viewer::prompt_delete,
        ));
    if visible { bar } else { bar.inert() }
}

/// Cross-fades one image into the next.
fn cross_fade(layer: El) -> El {
    layer.transition(Transition::opacity()).transition_motion(
        Curve::tween(0.28, Easing::EASE_OUT),
        Curve::tween(0.28, Easing::EASE_IN),
    )
}

fn backdrop(shown: &Shown, thumb: &Pixels) -> El {
    // Reach past the window so the blur has no dark edges.
    let reach = Some(-90.0);
    cross_fade(
        el().key(format!("backdrop-{}", shown.index))
            .a11y_hidden()
            .pin(reach, reach, reach, reach)
            .pixels_fit(thumb, SurfaceFit::Fill)
            .blur(46.0)
            .child(el().w_full().h_full().fill(Color::BLACK.alpha(0.4))),
    )
}

fn photo(viewer: &Viewer, shown: &Shown, pixels: &Pixels, frame: Frame, solid: bool) -> El {
    let zoom = &viewer.zoom;
    let (w, h) = frame.size(zoom);
    let (x, y) = frame.pan(zoom);
    // The shadow follows the image's edges, which a transparent image does not fill.
    let shadow = if solid { 0.35 } else { 0.0 };
    cross_fade(
        el().key(format!("photo-{}", shown.index))
            .absolute(0.0, 0.0)
            .size(frame.window.0, frame.window.1)
            .child(
                el().key("image")
                    .role("img")
                    .label(viewer.gallery.name(shown.index).into_owned())
                    .absolute(
                        (frame.window.0 - w) / 2.0 + x,
                        (frame.window.1 - h) / 2.0 + y,
                    )
                    .size(w, h)
                    .frame_motion(Curve::tween(0.22, Easing::EASE_OUT))
                    .shadow(0.0, 70.0, Color::BLACK.alpha(shadow))
                    .shadow_outside()
                    .pixels(pixels),
            ),
    )
}

fn gestures(stage: El, frame: Frame) -> El {
    stage
        .hit()
        .on_wheel(move |s: &mut Viewer, ev, tx| {
            let ratio = ev
                .ticks
                .map_or_else(|| (ev.dy / 500.0).exp(), |ticks| NOTCH.powf(ticks));
            s.zoom.offset = frame.pan(&s.zoom);
            s.zoom.by(ratio, frame.centered(ev.x, ev.y));
            s.wake(tx);
            tx.instant();
            true
        })
        .on_magnify(move |s: &mut Viewer, ev, tx| {
            s.zoom.offset = frame.pan(&s.zoom);
            s.zoom.by(1.0 + ev.delta, frame.centered(ev.x, ev.y));
            s.wake(tx);
            tx.instant();
            true
        })
        .on_double_press(move |s: &mut Viewer, tx: &mut Tx| {
            if s.zoom.factor > MIN_ZOOM {
                s.zoom = Zoom::default();
            } else if let Some(at) = tx.press_point() {
                s.zoom.to(2.0, frame.centered(at.x, at.y));
            }
        })
        .on_drag(move |s: &mut Viewer, drag, tx| {
            match drag.phase {
                Phase::Down => {
                    s.zoom.offset = frame.pan(&s.zoom);
                    s.zoom.grabbed = Some(s.zoom.offset);
                }
                Phase::Move => {
                    if let Some((x, y)) = s.zoom.grabbed {
                        s.zoom.offset = (x + drag.dx, y + drag.dy);
                        s.zoom.offset = frame.pan(&s.zoom);
                    }
                }
                Phase::Up => s.zoom.grabbed = None,
            }
            s.wake(tx);
        })
}

fn message(value: &'static str) -> El {
    text(value).font(MESSAGE).color(Color::srgb(0xdcdcdf))
}

pub fn view(viewer: &Viewer, cx: &mut Cx<Viewer>) -> El {
    cx.keyboard_focus_only();
    let window = cx.window_size();
    let mut cursor = Cursor::Default;
    let mut root = el()
        .key("viewer")
        .w_full()
        .h_full()
        .fill(Color::srgb(0x111215));
    let mut stage = el()
        .key("canvas")
        .absolute(0.0, 0.0)
        .size(window.0, window.1)
        .center();
    match &viewer.shown {
        Some(shown) => match &shown.image {
            Ok(image) => {
                // A blurred copy would show through transparent images, so they get a plain
                // background. The thumbnail averages every pixel, so its alpha tells.
                let thumb = viewer.thumbs.get(viewer.gallery.id(shown.index));
                let solid = thumb.filter(|thumb| images::opaque(thumb));
                if let Some(thumb) = solid {
                    root = root.child(backdrop(shown, thumb));
                }
                let frame = Frame::new(window, image.dimensions(), viewer.mode, cx.env().scale);
                let (w, h) = frame.size(&viewer.zoom);
                if viewer.zoom.factor > MIN_ZOOM && (w > window.0 || h > window.1) {
                    cursor = Cursor::Grab;
                }
                if let Some(tree) = &image.svg {
                    let scale = cx.env().scale;
                    let target = images::svg_target(w * scale, h * scale);
                    let tree = tree.clone();
                    viewer
                        .svg_render
                        .request_if_changed(&target, move |size| images::render_svg(&tree, size));
                }
                stage = gestures(stage, frame).child(photo(
                    viewer,
                    shown,
                    &image.pixels,
                    frame,
                    solid.is_some(),
                ));
            }
            Err(_) => stage = stage.child(message("Couldn’t open this image")),
        },
        None => stage = stage.child(message("Loading…")),
    }

    if let Some(dialog) = &viewer.deletion {
        return root.child(stage).child(veil()).child(dialog_motion(
            row()
                .key("delete-slot")
                .pin(Some(INSET), None, Some(INSET), Some(INSET))
                .center()
                .child(delete_dialog(viewer, dialog, window.0)),
            Transition::move_edge(Edge::Bottom)
                .combined(Transition::offset(0.0, INSET))
                .combined(Transition::opacity()),
        ));
    }
    if !viewer.controls.visible {
        cursor = Cursor::Hidden;
    }
    root = root.cursor(cursor);
    root.on_pointer_move_local(|s: &mut Viewer, _, tx| {
        // Only the hide timer changes while the controls are up, so skip the redraw.
        if s.controls.visible {
            tx.live_only();
        }
        s.wake(tx);
    })
    .child(stage)
    .child(
        row()
            .pin(Some(INSET), None, Some(INSET), Some(INSET))
            .center()
            .child(bar(viewer, window.0)),
    )
}

fn dialog_button(
    key: &'static str,
    label: &'static str,
    fill: Color,
    hover: Color,
    press: fn(&mut Viewer, &mut Tx),
) -> El {
    button(key, label, 92.0, true, press)
        .fill(fill)
        .hover_fill(hover)
        .focus_ring(2.0, 2.0, Color::WHITE)
        .on_key(move |s, event, tx| {
            if event.key == rune::Key::Enter || matches!(&event.key, rune::Key::Text(c) if c == " ")
            {
                press(s, tx);
                return true;
            }
            false
        })
        .child(text(label).font(DIALOG_ACTION).color(Color::WHITE))
}

fn dialog_motion(layer: El, transition: Transition) -> El {
    layer.transition(transition).transition_motion(
        Curve::Spring(Spring::new(0.34, 0.18)),
        Curve::tween(0.18, Easing::cubic(0.33, 0.0, 0.67, 0.33)),
    )
}

/// Dims the image behind the confirmation.
fn veil() -> El {
    dialog_motion(
        el().key("delete-veil")
            .a11y_hidden()
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(Color::BLACK.alpha(0.38)),
        Transition::opacity(),
    )
}

/// The confirmation, which takes the toolbar's place.
fn delete_dialog(viewer: &Viewer, dialog: &crate::DeleteDialog, window: f32) -> El {
    let cancel = |label| {
        dialog_button(
            "cancel",
            label,
            Color::WHITE.alpha(0.14),
            Color::WHITE.alpha(0.24),
            Viewer::dismiss_delete,
        )
    };
    let actions = row().gap(8.0);
    let (verb, end, note, actions) = match dialog {
        crate::DeleteDialog::Confirm => (
            "Delete",
            "?",
            "This permanently deletes the file from disk.",
            actions.child(cancel("Cancel")).child(dialog_button(
                "confirm-delete",
                "Delete",
                Color::srgb(0xc22f3d),
                Color::srgb(0xa92532),
                Viewer::confirm_delete,
            )),
        ),
        crate::DeleteDialog::Failed(error) => (
            "Couldn’t delete",
            "",
            error.as_str(),
            actions.child(cancel("Close")),
        ),
    };
    let name = viewer.gallery.filename();
    let title = |value| text(value).font(DIALOG_TITLE).color(Color::WHITE);
    let heading = row()
        .w_full()
        .help(viewer.gallery.current().display().to_string())
        .child(title(verb).mr(4.0))
        .child(filename(&name, DIALOG_TITLE).shrink())
        .child(title(end));
    let width = DIALOG.min(window - 2.0 * INSET);
    let one_row = width >= DIALOG_ONE_ROW;
    let summary = row()
        .center_y()
        .gap(14.0)
        .child(icon(&DELETE, 22.0).color(Color::srgb(0xff8f97)))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .child(heading)
                .child(text(note).font(DIALOG_NOTE).color(Color::srgb(0xdcdcdf))),
        );
    let panel = if one_row {
        row()
            .center_y()
            .gap(14.0)
            .child(summary.grow(1.0).shrink())
            .child(actions)
    } else {
        col()
            .gap(10.0)
            .child(summary.w_full())
            .child(row().w_full().child(rune::spacer()).child(actions))
    };
    glass(panel, 0.82, 0.6)
        .key("delete-dialog")
        .role("alertdialog")
        .label(format!("{verb} {name}{end} {note}"))
        .modal_tx(true, Viewer::dismiss_delete)
        .w(width)
        .pl(BAR_START)
        .pr(10.0)
        .pt(10.0)
        .pb(10.0)
}
