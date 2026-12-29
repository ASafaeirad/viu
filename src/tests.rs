use std::{fs, path::Path};

use rune::{Env, Runtime};

use super::*;

#[test]
fn gallery_starts_at_selected_file_and_wraps_in_natural_order() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    fs::create_dir(folder.join("folder.png")).unwrap();
    fs::write(folder.join("notes.txt"), "").unwrap();
    assert!(Gallery::open(folder).is_err());

    for name in ["pic1.jpg", "pic10.PNG", "Pic2.Jxl"] {
        fs::write(folder.join(name), "").unwrap();
    }
    let mut gallery = Gallery::open(&folder.join("Pic2.Jxl")).unwrap();
    assert_eq!(gallery.position(), (2, 3));
    gallery.step(1);
    assert_eq!(gallery.filename(), "pic10.PNG");
    gallery.step(1);
    assert_eq!(gallery.filename(), "pic1.jpg");
    gallery.step(-1);
    assert_eq!(gallery.filename(), "pic10.PNG");
}

#[test]
fn modern_formats_preserve_brightness_and_row_alignment() {
    jxl_oxide::integration::register_image_decoding_hook();
    // Solid #de7b47 swatches. AVIF and HEIC use 12-bit samples and padded rows.
    for ext in ["avif", "heic", "jxl", "webp"] {
        let path = Path::new("tests/fixtures").join(format!("swatch.{ext}"));
        let pixels = images::decode(&path).unwrap();
        assert_eq!(pixels.size(), (35, 23));
        for pixel in pixels.rgba().as_chunks::<4>().0 {
            assert!(
                pixel
                    .iter()
                    .zip([222, 123, 71, 255])
                    .all(|(value, expected)| value.abs_diff(expected) <= 5),
                "{ext} pixel {pixel:?}"
            );
        }
    }
}

#[test]
fn svg_preserves_straight_alpha_and_bad_files_return_errors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("transparent.SVG");
    fs::write(&path, r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"><rect width="1" height="1" fill="red" opacity=".5"/></svg>"#).unwrap();
    assert_eq!(images::decode(&path).unwrap().rgba(), [255, 0, 0, 128]);
    let broken = dir.path().join("bad.png");
    fs::write(&broken, b"not a PNG").unwrap();
    assert!(images::decode(&broken).is_err());
}

fn write_gif(path: &Path, width: u16, frames: &[([u8; 4], u16)]) {
    let mut gif = gif::Encoder::new(fs::File::create(path).unwrap(), width, 4, &[]).unwrap();
    gif.set_repeat(gif::Repeat::Infinite).unwrap();
    for &(color, delay_cs) in frames {
        let mut pixels = color.repeat(usize::from(width) * 4);
        let mut frame = gif::Frame::from_rgba(width, 4, &mut pixels);
        frame.delay = delay_cs;
        gif.write_frame(&frame).unwrap();
    }
}

fn open_image(path: &Path) -> Runtime<Viewer> {
    runtime(Gallery::open(path).unwrap(), images::decode(path).unwrap())
}

#[test]
fn animated_gif_uses_frame_delays_and_stops_on_navigation() {
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("animation.GIF");
    write_gif(&path, 8, &[(red, 8), (blue, 12)]);
    write_gif(&dir.path().join("still.gif"), 8, &[(blue, 0)]);
    let mut rt = open_image(&path);

    for (elapsed, color, next) in [(0.0, red, 0.08), (0.09, blue, 0.20), (0.12, red, 0.28)] {
        rt.frame(elapsed);
        let frame = rt.capture_subtree_pixels("image").unwrap();
        assert_eq!(frame.rgba(), color.repeat(8 * 4));
        assert!((rt.wake_deadline().unwrap() - next).abs() < 1e-6);
    }

    press(&mut rt, Key::Right);
    rt.settle_all();
    rt.frame(0.0);
    assert_eq!(rt.wake_deadline(), None);
}

#[test]
fn wide_gif_fits_the_texture_limit_and_still_animates() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.gif");
    let limit = rune::ImageLimits::new().max_side();
    write_gif(
        &path,
        (limit + 1) as u16,
        &[([255, 0, 0, 255], 8), ([0, 0, 255, 255], 12)],
    );
    let pixels = images::decode(&path).unwrap();
    assert_eq!(pixels.size(), (limit, 4));
    let rt = runtime(Gallery::open(&path).unwrap(), pixels);
    assert!(rt.wake_deadline().is_some());
}

#[test]
fn single_frame_gif_stays_idle_and_broken_gif_returns_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.gif");
    write_gif(&path, 8, &[([255, 0, 0, 255], 0)]);
    let mut rt = open_image(&path);
    assert_eq!(&bounds(&mut rt)[2..], &[8.0, 4.0]);
    assert_eq!(rt.wake_deadline(), None);

    fs::write(&path, b"GIF89a").unwrap();
    assert!(images::decode(&path).is_err());
}

fn runtime(gallery: Gallery, pixels: Pixels) -> Runtime<Viewer> {
    let mut viewer = Viewer::new(gallery);
    viewer.image = Some(Ok(pixels));
    let mut rt = Runtime::new(viewer, ui::view, (400.0, 240.0), Env::new(true, 1.0));
    rt.hooks.on_key_capture = Some(Viewer::on_key);
    rt.frame(0.0);
    rt
}

fn viewer(width: u32, height: u32) -> Runtime<Viewer> {
    let gallery = Gallery::open(Path::new("tests/fixtures")).unwrap();
    let pixels = Pixels::from_rgba(width, height, vec![255; (width * height * 4) as usize]);
    runtime(gallery, pixels)
}

fn bounds(rt: &mut Runtime<Viewer>) -> [f32; 4] {
    rt.settle_all();
    rt.frame(0.0);
    rt.presented("image").unwrap().0
}

fn press(rt: &mut Runtime<Viewer>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Default::default(),
    });
    rt.frame(0.0);
}

#[test]
fn keyboard_shortcuts_work_with_toolbar_focus() {
    let mut rt = viewer(80, 60);
    rt.focus_by_role("button", "Next image");
    let original = bounds(&mut rt);
    press(&mut rt, Key::Text("+".into()));
    assert_eq!(bounds(&mut rt)[2], original[2] * STEP);
    press(&mut rt, Key::Text("-".into()));
    assert_eq!(bounds(&mut rt), original);

    for (key, position) in [
        (Key::Right, 2),
        (Key::Down, 3),
        (Key::Left, 2),
        (Key::Up, 1),
    ] {
        press(&mut rt, key);
        assert_eq!(rt.state.gallery.position().0, position);
    }

    press(&mut rt, Key::Escape);
    assert_eq!(rt.shell_request, Some(rune::Shell::Quit));
}

#[test]
fn buttons_and_keys_control_the_same_image() {
    let mut rt = viewer(80, 60);
    let original = bounds(&mut rt);
    assert_eq!(&original[2..], &[80.0, 60.0]);
    rt.click_by_role("button", "Zoom in");
    assert_eq!(&bounds(&mut rt)[2..], &[100.0, 75.0]);
    press(&mut rt, Key::Text("-".into()));
    assert_eq!(bounds(&mut rt), original);
    rt.click_by_role("button", "Next image");
    assert_eq!(rt.state.gallery.position(), (2, 4));
    press(&mut rt, Key::Left);
    assert_eq!(rt.state.gallery.position(), (1, 4));
}

#[test]
fn large_image_fits_above_controls_and_wheel_zoom_resets() {
    let mut rt = viewer(800, 400);
    let fit = bounds(&mut rt);
    let controls = rt.presented("controls").unwrap().0;
    assert!(fit[1] + fit[3] < controls[1]);
    assert_eq!(fit[2], 2.0 * fit[3]);
    assert_eq!(fit[0] + fit[2] / 2.0, 200.0);

    rt.wheel_event(rune::WheelEvent::new(0.0, 60.0).at(200.0, 70.0));
    rt.frame(0.0);
    assert!(bounds(&mut rt)[2] > fit[2]);
    press(&mut rt, Key::Text("0".into()));
    assert_eq!(bounds(&mut rt), fit);
}
