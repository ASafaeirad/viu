use rune::tok::type_;
use rune::{Color, Cursor, Cx, El, Icon, Tx, col, el, icon, row, text};

use crate::{STEP, Viewer};

const MARGIN: f32 = 16.0;
const BUTTON: f32 = 38.0;
const BAR_PADDING: f32 = 5.0;
const BAR_HEIGHT: f32 = BUTTON + BAR_PADDING * 2.0;
const MIN_ZOOM: f32 = 0.1;
const MAX_ZOOM: f32 = 32.0;

pub struct Zoom {
    factor: f32,
    offset: (f32, f32),
}

impl Default for Zoom {
    fn default() -> Self {
        Self {
            factor: 1.0,
            offset: (0.0, 0.0),
        }
    }
}

impl Zoom {
    pub fn by(&mut self, ratio: f32) {
        self.at(ratio, (0.0, 0.0));
    }

    // Keep the point under the pointer still as the image grows.
    fn at(&mut self, ratio: f32, (x, y): (f32, f32)) {
        let factor = (self.factor * ratio).clamp(MIN_ZOOM, MAX_ZOOM);
        let change = factor / self.factor;
        self.offset = if factor <= 1.0 {
            (0.0, 0.0)
        } else {
            (
                x + (self.offset.0 - x) * change,
                y + (self.offset.1 - y) * change,
            )
        };
        self.factor = factor;
    }
}

macro_rules! glyph {
    ($name:ident, $path:literal) => {
        static $name: Icon = Icon {
            name: stringify!($name),
            view: 24.0,
            body: concat!(r#"<path fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d=""#, $path, r#""/>"#),
        };
    };
}

glyph!(PREV, "M15 5l-7 7 7 7");
glyph!(NEXT, "M9 5l7 7-7 7");
glyph!(MINUS, "M5 12h14");
glyph!(PLUS, "M5 12h14M12 5v14");
glyph!(QUIT, "M6 6l12 12M6 18L18 6");

fn button(
    glyph: &'static Icon,
    label: &'static str,
    enabled: bool,
    press: fn(&mut Viewer, &mut Tx),
) -> El {
    let control = el()
        .key(glyph.name)
        .role("button")
        .label(label)
        .size(BUTTON, BUTTON)
        .radius(11.0)
        .center()
        .child(icon(glyph, 20.0).color(Color::srgb(0xf0f0f3)));
    if enabled {
        control
            .focusable(true)
            .cursor(Cursor::Pointer)
            .focus_ring(2.0, 0.0, Color::srgb(0xa6c8ff))
            .hover_fill(Color::srgb(0x38393f))
            .press(Color::WHITE.alpha(0.1))
            .on_press(press)
    } else {
        control.disabled(true).opacity(0.3)
    }
}

fn separator() -> El {
    el().size(1.0, 20.0)
        .ml(6.0)
        .mr(6.0)
        .fill(Color::WHITE.alpha(0.14))
}

fn readout(value: String, width: f32) -> El {
    el().w(width)
        .h(BUTTON)
        .center()
        .child(text(value).font(type_::LABEL).color(Color::srgb(0xdcdde1)))
}

fn toolbar(viewer: &Viewer, scale: Option<f32>) -> El {
    let (index, count) = viewer.gallery.position();
    let percent = match scale {
        Some(s) if s < 0.01 => "<1%".into(),
        Some(s) => format!("{:.0}%", s * 100.0),
        None => "—".into(),
    };
    let counter_width = if count < 1000 { 62.0 } else { 90.0 };
    row()
        .key("controls")
        .center()
        .padding(BAR_PADDING)
        .radius(16.0)
        .fill(Color::srgb(0x242529))
        .border(1.0, Color::WHITE.alpha(0.09))
        .shadow(4.0, 16.0, Color::BLACK.alpha(0.25))
        .child(button(&PREV, "Previous image", count > 1, |s, tx| {
            s.navigate(-1, tx)
        }))
        .child(readout(format!("{index} / {count}"), counter_width))
        .child(button(&NEXT, "Next image", count > 1, |s, tx| {
            s.navigate(1, tx)
        }))
        .child(separator())
        .child(button(
            &MINUS,
            "Zoom out",
            scale.is_some() && viewer.zoom.factor > MIN_ZOOM,
            |s, _| s.zoom.by(1.0 / STEP),
        ))
        .child(readout(percent, 56.0))
        .child(button(
            &PLUS,
            "Zoom in",
            scale.is_some() && viewer.zoom.factor < MAX_ZOOM,
            |s, _| s.zoom.by(STEP),
        ))
        .child(separator())
        .child(button(&QUIT, "Quit", true, |_, tx| tx.quit()))
}

fn place(available: f32, size: f32, offset: f32) -> f32 {
    let space = available - size;
    if space >= 0.0 {
        space / 2.0
    } else {
        (space / 2.0 + offset).clamp(space, 0.0)
    }
}

pub fn view(viewer: &Viewer, cx: &mut Cx<Viewer>) -> El {
    cx.keyboard_focus_only();
    let (width, height) = cx.window_size();
    let width = (width - 2.0 * MARGIN).max(1.0);
    let height = (height - 3.0 * MARGIN - BAR_HEIGHT).max(1.0);
    let mut stage = el()
        .key("canvas")
        .size(width, height)
        .center()
        .clip_rounded(0.0);
    let mut scale = None;
    match &viewer.image {
        Some(Ok(pixels)) => {
            let (w, h) = pixels.size();
            let (w, h) = (w as f32, h as f32);
            let density = cx.env().scale;
            let fit = (width / w).min(height / h).min(1.0 / density);
            let zoom = fit * viewer.zoom.factor;
            scale = Some(zoom * density);
            let (w, h) = (w * zoom, h * zoom);
            let x = place(width, w, viewer.zoom.offset.0);
            let y = place(height, h, viewer.zoom.offset.1);
            stage = stage
                .child(
                    el().key("image")
                        .role("img")
                        .label(viewer.gallery.filename().into_owned())
                        .absolute(x, y)
                        .size(w, h)
                        .pixels(pixels),
                )
                .hit()
                .on_wheel(move |s: &mut Viewer, ev, _| {
                    let ratio = ev
                        .ticks
                        .map_or_else(|| (ev.dy / 250.0).exp(), |ticks| STEP.powf(ticks));
                    s.zoom.at(ratio, (ev.x - width / 2.0, ev.y - height / 2.0));
                    true
                })
                .on_magnify(move |s: &mut Viewer, ev, _| {
                    s.zoom
                        .at(1.0 + ev.delta, (ev.x - width / 2.0, ev.y - height / 2.0));
                    true
                });
        }
        Some(Err(_)) => {
            stage = stage.child(
                text("Couldn’t open this image")
                    .font(type_::BODY)
                    .color(Color::srgb(0xc2c3c8)),
            );
        }
        None => {
            stage = stage.child(
                text("Loading…")
                    .font(type_::BODY)
                    .color(Color::srgb(0x96979f)),
            );
        }
    }

    col()
        .w_full()
        .h_full()
        .padding(MARGIN)
        .gap(MARGIN)
        .fill(Color::srgb(0x111215))
        .child(stage)
        .child(row().w_full().center().child(toolbar(viewer, scale)))
}
