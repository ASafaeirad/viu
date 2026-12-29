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
    assert_eq!((gallery.index(), gallery.len()), (1, 3));
    gallery.select(gallery.neighbor(1));
    assert_eq!(gallery.filename(), "pic10.PNG");
    gallery.select(gallery.neighbor(1));
    assert_eq!(gallery.filename(), "pic1.jpg");
    gallery.select(gallery.neighbor(-1));
    assert_eq!(gallery.filename(), "pic10.PNG");
}

#[test]
fn modern_formats_preserve_brightness_and_row_alignment() {
    viu_core::register_image_decoding_hook();
    // Solid #de7b47 swatches. AVIF and HEIC use 12-bit samples and padded rows.
    for ext in ["avif", "heic", "jxl", "webp"] {
        let path = Path::new("tests/fixtures").join(format!("swatch.{ext}"));
        let pixels = images::decode(&path).unwrap().pixels;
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
    assert_eq!(
        &images::decode(&path).unwrap().pixels.rgba()[..4],
        &[255, 0, 0, 128]
    );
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
        assert!(frame.rgba().as_chunks::<4>().0.iter().all(|p| *p == color));
        assert!((rt.wake_deadline().unwrap() - next).abs() < 1e-6);
    }

    // The animation plays on until the next image is ready to replace it.
    press(&mut rt, Key::Right);
    assert_eq!(rt.state.gallery.filename(), "still.gif");
    show(
        &mut rt,
        images::decode(&dir.path().join("still.gif"))
            .unwrap()
            .pixels,
    );
    // Let the controls hide, so their countdown is not what keeps the window awake.
    idle(&mut rt);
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
    let pixels = images::decode(&path).unwrap().pixels;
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

fn runtime(gallery: Gallery, pixels: impl Into<images::Image>) -> Runtime<Viewer> {
    sized_runtime(gallery, pixels, (400.0, 240.0))
}

fn sized_runtime(
    gallery: Gallery,
    pixels: impl Into<images::Image>,
    size: (f32, f32),
) -> Runtime<Viewer> {
    let loaded = Loaded::new(pixels.into());
    let mut viewer = Viewer::new(gallery, None);
    let index = viewer.gallery.index();
    viewer.thumbs.insert(viewer.gallery.id(index), loaded.thumb);
    viewer.shown = Some(Shown {
        index,
        image: Ok(loaded.image),
        backdrop: loaded.backdrop,
    });
    let mut rt = Runtime::new(viewer, ui::view, size, Env::new(true, 1.0));
    rt.hooks.on_key_capture = Some(Viewer::on_key);
    rt.poll = Some(Viewer::poll);
    rt.frame(0.0);
    rt
}

/// Lands a finished decode, as the loader does.
fn show(rt: &mut Runtime<Viewer>, pixels: Pixels) {
    rt.update(|viewer, tx| viewer.receive(Ok(Loaded::new(pixels.into())), tx));
    rt.frame(0.0);
}

/// Leaves the window alone until the controls hide.
fn idle(rt: &mut Runtime<Viewer>) {
    rt.frame(HIDE_AFTER + 0.1);
    rt.settle_all();
    rt.frame(0.0);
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
    assert_eq!(bounds(&mut rt)[2], original[2] * 1.25);
    press(&mut rt, Key::Text("-".into()));
    assert_eq!(bounds(&mut rt), original);

    for (key, index) in [
        (Key::Right, 1),
        (Key::Down, 2),
        (Key::Left, 1),
        (Key::Up, 0),
    ] {
        press(&mut rt, key);
        assert_eq!(rt.state.gallery.index(), index);
    }

    press(&mut rt, Key::Escape);
    assert_eq!(rt.shell_request, Some(rune::Shell::Quit));
}

#[test]
fn buttons_and_keys_control_the_same_image() {
    let mut rt = viewer(80, 60);
    let original = bounds(&mut rt);
    rt.click_by_role("button", "Zoom in");
    assert_eq!(bounds(&mut rt)[2], original[2] * 1.25);
    press(&mut rt, Key::Text("-".into()));
    assert_eq!(bounds(&mut rt), original);
    press(&mut rt, Key::Text("+".into()));
    rt.click_by_role("button", "Reset zoom");
    assert_eq!(bounds(&mut rt), original);
    rt.click_by_role("button", "Next image");
    assert_eq!(rt.state.gallery.index(), 1);
    press(&mut rt, Key::Left);
    assert_eq!(rt.state.gallery.index(), 0);
}

#[test]
fn auto_caps_zoom_at_actual_pixels_and_fit_can_enlarge() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("viu/zoom");
    let mut rt = viewer(80, 60);
    rt.state.mode_path = Some(path.clone());
    assert_eq!(bounds(&mut rt), [160.0, 90.0, 80.0, 60.0]);
    rt.set_viewport((400.0, 240.0), 2.0);
    assert_eq!(bounds(&mut rt), [180.0, 105.0, 40.0, 30.0]);

    rt.click_by_role("button", "Fit image to window");
    assert_eq!(bounds(&mut rt), [40.0, 0.0, 320.0, 240.0]);
    let gallery = Gallery::open(Path::new("tests/fixtures")).unwrap();
    assert_eq!(Viewer::new(gallery, Some(path.clone())).mode, ZoomMode::Fit);
    press(&mut rt, Key::Text("+".into()));
    show(&mut rt, Pixels::from_rgba(20, 20, vec![255; 20 * 20 * 4]));
    assert_eq!(bounds(&mut rt), [80.0, 0.0, 240.0, 240.0]);

    rt.click_by_role("button", "Use automatic zoom");
    assert_eq!(bounds(&mut rt), [195.0, 115.0, 10.0, 10.0]);
    assert_eq!(fs::read_to_string(path).unwrap(), "Auto");
}

#[test]
fn f_switches_modes_even_when_zoomed_in() {
    let mut rt = viewer(80, 60);
    press(&mut rt, Key::Text("+".into()));
    press(&mut rt, Key::Text("f".into()));
    assert_eq!(bounds(&mut rt), [40.0, 0.0, 320.0, 240.0]);
    press(&mut rt, Key::Text("F".into()));
    assert_eq!(bounds(&mut rt), [160.0, 90.0, 80.0, 60.0]);
}

#[test]
fn image_fills_the_window_and_wheel_zoom_resets() {
    let mut rt = viewer(800, 400);
    let fit = bounds(&mut rt);
    assert_eq!(fit, [0.0, 20.0, 400.0, 200.0]);

    rt.wheel_event(rune::WheelEvent::new(0.0, 60.0).at(200.0, 70.0));
    rt.frame(0.0);
    assert!(bounds(&mut rt)[2] > fit[2]);
    press(&mut rt, Key::Text("0".into()));
    assert_eq!(bounds(&mut rt), fit);
    for _ in 0..20 {
        press(&mut rt, Key::Text("+".into()));
    }
    assert_eq!(bounds(&mut rt)[2], fit[2] * 4.0);
}

#[test]
fn controls_hide_when_idle_and_return_on_input() {
    let mut rt = viewer(80, 60);
    let opacity = |rt: &mut Runtime<Viewer>| {
        bounds(rt);
        rt.presented("controls").unwrap().1
    };
    press(&mut rt, Key::Text("+".into()));
    assert_eq!(opacity(&mut rt), 1.0);
    idle(&mut rt);
    assert_eq!(opacity(&mut rt), 0.0);
    press(&mut rt, Key::Text("-".into()));
    assert_eq!(opacity(&mut rt), 1.0);

    // Keyboard focus in the bar keeps it up.
    rt.focus_by_role("button", "Zoom in");
    rt.frame(0.0);
    idle(&mut rt);
    assert_eq!(opacity(&mut rt), 1.0);
}

#[test]
fn filmstrip_selects_images() {
    let gallery = Gallery::open(Path::new("tests/fixtures")).unwrap();
    let pixels = Pixels::from_rgba(1, 1, vec![255; 4]);
    let mut rt = sized_runtime(gallery, pixels, (1280.0, 800.0));
    rt.click_by_role("button", "Image 3, swatch.jxl");
    assert_eq!(rt.state.gallery.filename(), "swatch.jxl");
}

#[test]
fn prepared_navigation_reuses_the_photo_thumbnail_and_blur_in_either_direction() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..3 {
        image::RgbaImage::from_pixel(100, 40, image::Rgba([i * 50, 20, 30, 255]))
            .save(dir.path().join(format!("{i}.png")))
            .unwrap();
    }
    let gallery = Gallery::open(dir.path()).unwrap();
    let mut thumbs = Thumbs::default();
    let (wake, ready) = std::sync::mpsc::channel();
    thumbs.start(std::sync::Arc::new(move || wake.send(()).unwrap()));
    let buffer = |pixels: &Pixels| pixels.with_rgba(|_, _, bytes| bytes.as_ptr()).unwrap();
    for (direction, index) in [(1, 1), (-1, 2)] {
        thumbs.prepare(&gallery, direction);
        ready
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(thumbs.take());
        let item = thumbs.take_prepared().unwrap();
        assert!(thumbs.take_prepared().is_none());
        let photo = item.value.image.pixels.clone();
        let blur = item.value.backdrop.clone().unwrap();
        let loaded = Loaded::load(gallery.path(index), Some(item)).unwrap();
        assert_eq!(buffer(&photo), buffer(&loaded.image.pixels));
        assert_eq!(buffer(&blur), buffer(loaded.backdrop.as_ref().unwrap()));
        assert_eq!(
            buffer(thumbs.get(gallery.id(index)).unwrap()),
            buffer(loaded.thumb.as_ref().unwrap())
        );
    }
}

#[test]
fn selection_rechecks_the_file_before_showing_a_prepared_photo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.png");
    let replacement = dir.path().join("new.png");
    let fixture = |red| image::RgbaImage::from_pixel(10, 10, image::Rgba([red, 20, 30, 255]));
    let prepare = || {
        Prepared::new(path.clone(), |data| {
            Loaded::new(images::Image::from_raster(data))
        })
        .unwrap()
    };
    fixture(50).save(&path).unwrap();
    let old = prepare();
    fixture(200).save(&replacement).unwrap();
    fs::rename(replacement, &path).unwrap();
    let loaded = Loaded::load(&path, Some(old)).unwrap();
    assert_eq!(loaded.image.pixels.rgba()[0], 200);
    let old = prepare();
    fs::remove_file(&path).unwrap();
    assert!(Loaded::load(&path, Some(old)).is_err());
}

#[test]
fn reduced_upload_covers_both_physical_axes_and_preserves_transparency() {
    let mut data = image::RgbaImage::from_pixel(1200, 100, image::Rgba([10, 20, 30, 255]));
    let photo = images::Image::from_raster(data.clone());
    assert_eq!(photo.dimensions(), (1200., 100.));
    assert_eq!(photo.pixels_at(600., 50.).size(), (600, 50));
    assert_eq!(photo.pixels_at(601., 50.).size(), (1200, 100));
    assert_eq!(photo.pixels_at(600., 51.).size(), (1200, 100));
    data.put_pixel(1, 1, image::Rgba([1, 2, 3, 0]));
    let photo = images::Image::from_raster(data);
    assert_eq!(photo.pixels_at(600., 50.).size(), (1200, 100));
}

#[test]
fn rgb_filmstrip_matches_the_full_decode_thumbnail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.jpg");
    image::RgbImage::from_fn(329, 171, |x, y| image::Rgb([x as u8, y as u8, 70]))
        .save(&path)
        .unwrap();
    let thumb = images::filmstrip(&path).unwrap();
    let image = images::decode(&path).unwrap();
    let expected = images::thumbnail(&image.pixels).unwrap();
    assert_eq!(thumb.size(), expected.size());
    assert!(thumb.rgba() == expected.rgba());
}

#[test]
fn thumbnails_keep_their_shape_and_stay_small() {
    let image = |w: u32, h: u32| Pixels::from_rgba(w, h, vec![255; (w * h * 4) as usize]);
    let size = |w, h| images::thumbnail(&image(w, h)).unwrap().size();
    assert_eq!(size(1760, 880), (176, 88));
    assert_eq!(size(5120, 100), (512, 10));
    assert_eq!(size(20, 10), (20, 10));
}

#[test]
fn pointer_wakes_controls_and_double_click_zooms_for_panning() {
    let mut rt = viewer(800, 400);
    rt.pointer_move(100.0, 100.0);
    rt.frame(0.0);
    idle(&mut rt);
    assert!(!rt.state.controls.visible);
    assert_eq!(rt.cursor(), rune::Cursor::Hidden);
    rt.pointer_move(110.0, 100.0);
    rt.frame(0.0);
    assert!(rt.state.controls.visible);

    let fit = bounds(&mut rt);
    for _ in 0..2 {
        rt.pointer_down(200.0, 60.0);
        rt.pointer_up(200.0, 60.0);
    }
    rt.frame(0.0);
    let zoomed = bounds(&mut rt);
    assert_eq!(zoomed[2], fit[2] * 2.0);
    assert_eq!(rt.cursor(), rune::Cursor::Grab);

    rt.pointer_down(200.0, 60.0);
    rt.pointer_move(230.0, 60.0);
    rt.frame(0.0);
    assert_eq!(bounds(&mut rt)[0], zoomed[0] + 30.0);
    // Panning stops at the image's edge.
    rt.pointer_move(2000.0, 60.0);
    rt.pointer_up(2000.0, 60.0);
    rt.frame(0.0);
    assert_eq!(bounds(&mut rt)[0], 0.0);
}

#[test]
fn filmstrip_centers_the_current_image() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..200 {
        write_gif(&dir.path().join(format!("{i}.gif")), 4, &[([255; 4], 0)]);
    }
    let gallery = Gallery::open(&dir.path().join("100.gif")).unwrap();
    let pixels = Pixels::from_rgba(1, 1, vec![255; 4]);
    let mut rt = sized_runtime(gallery, pixels, (1280.0, 800.0));
    let off_center = |rt: &mut Runtime<Viewer>, key: &str| {
        rt.settle_all();
        rt.frame(0.0);
        rt.frame(0.0);
        let strip = rt.presented("strip").unwrap().0;
        let thumb = rt.presented(key).unwrap().0;
        (thumb[0] + thumb[2] / 2.0 - strip[0] - strip[2] / 2.0).abs()
    };
    assert!(off_center(&mut rt, "thumb-100") < 1.0);
    let before = rt.presented("thumb-101").unwrap().0[0];
    press(&mut rt, Key::Right);
    rt.frame(0.1);
    let sliding = rt.presented("thumb-101").unwrap().0[0];
    assert!(off_center(&mut rt, "thumb-101") < 1.0);
    let after = rt.presented("thumb-101").unwrap().0[0];
    assert!(before > sliding && sliding > after);
}

#[test]
fn resizing_keeps_the_image_and_filmstrip_in_place() {
    let gallery = Gallery::open(&Path::new("tests/fixtures").join("swatch.webp")).unwrap();
    let pixels = Pixels::from_rgba(8, 4, vec![255; 8 * 4 * 4]);
    let mut rt = sized_runtime(gallery, pixels, (1280.0, 800.0));
    rt.step_viewport((560.0, 500.0), 1.0);
    rt.frame(0.0);
    // Everything lands at once instead of trailing the window's edge.
    let resized = ["image", "controls", "thumb-3"].map(|key| rt.presented(key).unwrap().0);
    rt.settle_all();
    rt.frame(0.0);
    let settled = ["image", "controls", "thumb-3"].map(|key| rt.presented(key).unwrap().0);
    assert_eq!(resized, settled);
}

#[test]
fn backdrop_is_blurred_before_display_and_filmstrip_stays_sharp() {
    let mut rgba = [0, 0, 0, 255].repeat(88 * 88);
    rgba[44 * 88 * 4..].fill(255);
    let loaded = Loaded::new(Pixels::from_rgba(88, 88, rgba).into());
    let edge = |pixels: &Pixels| {
        pixels
            .with_rgba(|_, _, bytes| [43, 44].map(|row| bytes[(row * 88 + 44) * 4]))
            .unwrap()
    };
    assert_eq!(edge(loaded.thumb.as_ref().unwrap()), [0, 255]);
    let [dark, light] = edge(loaded.backdrop.as_ref().unwrap());
    assert!(0 < dark && dark < light && light < 255);
}

#[test]
fn only_solid_images_get_a_blurred_backdrop() {
    let backdrop = |alpha: u8| {
        let mut rgba = [200, 100, 50, 255].repeat(400 * 300);
        // A transparent strip along the top.
        for pixel in rgba.as_chunks_mut::<4>().0[..400 * 20].iter_mut() {
            pixel[3] = alpha;
        }
        let gallery = Gallery::open(Path::new("tests/fixtures")).unwrap();
        let rt = runtime(gallery, Pixels::from_rgba(400, 300, rgba));
        rt.presented("backdrop-0").is_some()
    };
    assert!(backdrop(255));
    assert!(!backdrop(0));
}

#[test]
fn svg_fits_fractional_viewbox_and_renders_at_display_resolution() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("small.svg");
    fs::write(&path, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2.5 1.25"><rect width="1.25" height="1.25" fill="red"/></svg>"#).unwrap();
    let mut rt = open_image(&path);
    rt.click_by_role("button", "Fit image to window");
    assert_eq!(bounds(&mut rt), [0.0, 20.0, 400.0, 200.0]);
    wait_for_svg(&mut rt, (400, 200));
    let frame = rt.capture_subtree_pixels("image").unwrap();
    assert_eq!(
        &frame.rgba()[199 * 4..201 * 4],
        &[255, 0, 0, 255, 0, 0, 0, 0]
    );

    press(&mut rt, Key::Text("+".into()));
    wait_for_svg(&mut rt, (500, 250));
    rt.set_viewport((640.0, 240.0), 2.0);
    wait_for_svg(&mut rt, (1200, 600));
    press(&mut rt, Key::Text("0".into()));
    wait_for_svg(&mut rt, (960, 480));
    assert_eq!(bounds(&mut rt), [80.0, 0.0, 480.0, 240.0]);
}

fn wait_for_svg(rt: &mut Runtime<Viewer>, expected: (u32, u32)) {
    let start = std::time::Instant::now();
    loop {
        rt.frame(0.0);
        let image = rt.state.shown.as_ref().unwrap().image.as_ref().unwrap();
        if image.pixels.size() == expected {
            return;
        }
        if start.elapsed().as_secs() >= 3 {
            panic!("expected {expected:?}, got {:?}", image.pixels.size());
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn svg_icon_renders_at_window_size_even_with_small_intrinsic_dimensions() {
    let mut rt = open_image(Path::new("icon.svg"));
    rt.click_by_role("button", "Fit image to window");
    rt.set_viewport((2000.0, 1250.0), 1.0);
    wait_for_svg(&mut rt, (1250, 1250));
    assert_eq!(bounds(&mut rt), [375.0, 0.0, 1250.0, 1250.0]);
}

#[test]
fn deletion_requires_confirmation_and_preserves_neighbors() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ["a.gif", "b.gif", "c.gif"].map(|name| dir.path().join(name));
    for path in &paths {
        write_gif(path, 8, &[([255; 4], 0)]);
    }
    let mut rt = open_image(&paths[1]);
    press(&mut rt, Key::Delete);
    press(&mut rt, Key::Right);
    press(&mut rt, Key::Delete);
    assert_eq!(rt.state.gallery.current(), paths[1]);
    assert!(paths[1].exists());
    press(&mut rt, Key::Escape);
    assert!(rt.shell_request.is_none());
    assert!(rt.state.deletion.is_none());
    rt.click_by_role("button", "Delete image");
    rt.click_by_role("button", "Cancel");
    assert!(paths[1].exists());
    press(&mut rt, Key::Delete);
    rt.click_by_role("button", "Delete");
    assert!(!paths[1].exists());
    assert_eq!(rt.state.gallery.current(), paths[2]);
    assert_eq!(rt.state.gallery.id(1), 2);
    for index in [2, 0] {
        show(&mut rt, images::decode(&paths[index]).unwrap().pixels);
        assert_eq!(rt.state.gallery.current(), paths[index]);
        press(&mut rt, Key::Delete);
        rt.click_by_role("button", "Delete");
        assert!(!paths[index].exists());
    }
    assert_eq!(rt.shell_request, Some(rune::Shell::Quit));
}

#[test]
fn failed_deletion_keeps_the_gallery_intact() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gone.gif");
    write_gif(&path, 8, &[([255; 4], 0)]);
    let mut rt = open_image(&path);
    press(&mut rt, Key::Delete);
    fs::remove_file(&path).unwrap();
    rt.click_by_role("button", "Delete");
    assert!(matches!(rt.state.deletion, Some(DeleteDialog::Failed(_))));
    rt.click_by_role("button", "Close");
    assert_eq!(rt.state.gallery.current(), path);
    assert!(rt.shell_request.is_none());
}

#[test]
fn delete_is_blocked_while_the_previous_image_is_still_on_screen() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.gif", "b.gif"] {
        write_gif(&dir.path().join(name), 8, &[([255; 4], 0)]);
    }
    let mut rt = open_image(&dir.path().join("a.gif"));
    rt.update(|viewer, tx| {
        viewer.navigate(1, tx);
        viewer.on_key(
            &KeyEvent {
                key: Key::Delete,
                mods: Default::default(),
            },
            tx,
        );
        assert!(viewer.deletion.is_none());
    });
}

#[test]
fn delete_dialog_flies_in_and_out_from_below() {
    let mut rt = viewer(80, 60);
    let dialog_y = |rt: &Runtime<Viewer>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("delete-dialog"))
            .map(|e| e.rect[1])
    };
    for width in [1040.0, 400.0] {
        rt.set_viewport((width, 500.0), 1.0);
        rt.frame(0.0);
        press(&mut rt, Key::Delete);
        rt.frame(0.08);
        let entering = dialog_y(&rt).unwrap();
        rt.settle_all();
        rt.frame(0.0);
        let settled = dialog_y(&rt).unwrap();
        assert!(entering > settled);
        press(&mut rt, Key::Escape);
        rt.frame(0.08);
        assert!(dialog_y(&rt).unwrap() > settled);
        rt.settle_all();
        rt.frame(0.0);
        assert_eq!(dialog_y(&rt), None);
    }
}

#[test]
fn delete_dialog_keyboard_focus() {
    let focused = |rt: &Runtime<Viewer>| {
        rt.elements()
            .into_iter()
            .find(|e| e.focused)
            .and_then(|e| e.key)
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir
        .path()
        .join("Sunset over the mountains and a very long filename 0123456789.gif");
    write_gif(&path, 8, &[([255; 4], 0)]);
    let mut rt = open_image(&path);
    rt.click_by_role("button", "Delete image");
    rt.frame(0.0);
    assert_eq!(focused(&rt).as_deref(), Some("confirm-delete"));
    press(&mut rt, Key::Left);
    assert_eq!(focused(&rt).as_deref(), Some("cancel"));
    press(&mut rt, Key::Right);
    assert_eq!(focused(&rt).as_deref(), Some("confirm-delete"));
    press(&mut rt, Key::Tab);
    assert_eq!(focused(&rt).as_deref(), Some("cancel"));
    press(&mut rt, Key::Enter);
    assert!(path.exists());
    assert!(rt.state.deletion.is_none());
    press(&mut rt, Key::Delete);
    assert_eq!(focused(&rt).as_deref(), Some("confirm-delete"));
    press(&mut rt, Key::Enter);
    assert!(!path.exists());
}

#[test]
fn clicking_outside_the_delete_prompt_cancels_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir
        .path()
        .join("desert-panorama_2026-11-08_final-export-for-print_v3-with-a-long-name.gif");
    write_gif(&path, 8, &[([90, 120, 160, 255], 0)]);
    let mut rt = open_image(&path);
    for width in [1040.0, 400.0] {
        rt.set_viewport((width, 500.0), 1.0);
        press(&mut rt, Key::Delete);
        rt.settle_all();
        rt.frame(0.0);
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("delete-dialog"))
            .unwrap()
            .rect;
        assert_eq!(w, f32::min(600.0, width - 48.0));
        assert_eq!(y + h, 476.0);
        rt.pointer_down(x + 5.0, y + h / 2.0);
        rt.pointer_up(x + 5.0, y + h / 2.0);
        rt.frame(0.0);
        assert!(rt.state.deletion.is_some());
        rt.pointer_down(5.0, 5.0);
        rt.pointer_up(5.0, 5.0);
        rt.frame(0.0);
        assert!(rt.state.deletion.is_none());
        assert!(path.exists());
    }
}
