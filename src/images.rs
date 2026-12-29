use std::borrow::Cow;
use std::fs;
use std::path::{self, Path, PathBuf};
use std::sync::Arc;

use image::metadata::{Cicp, CicpTransferCharacteristics, Orientation};
use image::{
    ColorType, DynamicImage, ImageBuffer, ImageDecoder, ImageFormat, ImageReader, Limits, Rgba,
    imageops,
};
use libheif_rs::{ColorSpace, DecodingOptions, HeifContext, LibHeif, RgbChroma, StreamReader};
use resvg::{tiny_skia, usvg};
use rune::{ImageCache, ImageLimits, Pixels};

pub const EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jfif", "jpe", "png", "apng", "gif", "webp", "avif", "heif", "heic", "jxl",
    "svg", "svgz", "bmp", "ico", "tiff", "tif", "tga", "qoi", "dds", "hdr", "exr", "pbm", "pgm",
    "ppm", "pnm", "pam", "ff",
];

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn filename(path: &Path) -> Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}

pub struct Gallery {
    files: Vec<(usize, PathBuf)>,
    index: usize,
}

impl Gallery {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        let path = path::absolute(path)?;
        let selected = fs::metadata(&path)?.is_file();
        let dir = if selected {
            path.parent().unwrap()
        } else {
            &path
        };

        let mut files = Vec::new();
        match fs::read_dir(dir) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let file = entry.path();
                    if file != path
                        && EXTENSIONS.contains(&extension(&file).as_str())
                        && file.is_file()
                    {
                        files.push(file);
                    }
                }
            }
            // A readable file can live in a directory we cannot list.
            Err(_) if selected => {}
            Err(error) => return Err(error),
        }
        if selected {
            files.push(path.clone());
        }
        if files.is_empty() {
            return Err(std::io::Error::other("no supported images in this folder"));
        }

        files.sort_by(|a, b| {
            natord::compare_ignore_case(&filename(a), &filename(b)).then_with(|| a.cmp(b))
        });
        let index = files.iter().position(|file| file == &path).unwrap_or(0);
        Ok(Self {
            files: files.into_iter().enumerate().collect(),
            index,
        })
    }

    pub fn current(&self) -> &Path {
        self.path(self.index)
    }

    pub fn path(&self, index: usize) -> &Path {
        &self.files[index].1
    }

    /// Stable thumbnail key even when earlier files are removed.
    pub fn id(&self, index: usize) -> usize {
        self.files[index].0
    }

    /// Keep a valid selection until the window closes on the final file.
    pub fn delete_current(&mut self) -> std::io::Result<bool> {
        fs::remove_file(self.current())?;
        if self.len() == 1 {
            return Ok(false);
        }
        self.files.remove(self.index);
        self.select(self.index);
        Ok(true)
    }

    pub fn filename(&self) -> Cow<'_, str> {
        filename(self.current())
    }

    pub fn name(&self, index: usize) -> Cow<'_, str> {
        filename(self.path(index))
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn select(&mut self, index: usize) {
        self.index = index.min(self.files.len() - 1);
    }

    /// The index `direction` images away, wrapping at both ends.
    pub fn neighbor(&self, direction: isize) -> usize {
        (self.index as isize + direction).rem_euclid(self.files.len() as isize) as usize
    }
}

/// Bake the blur into the thumbnail copy so CPU startup and GPU frames look alike.
pub fn blurred_backdrop(thumb: &Pixels, size: (f32, f32)) -> Option<Pixels> {
    thumb.with_rgba(|w, h, rgba| {
        // A blurred copy would show through transparent images.
        if rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 255) {
            return None;
        }
        // Convert the former 46 px blur to thumbnail pixels at the initial Fill scale.
        let scale = (size.0 / w as f32).max(size.1 / h as f32);
        let source = ImageBuffer::<Rgba<u8>, _>::from_raw(w, h, rgba.to_vec())?;
        let blurred = imageops::fast_blur(&source, (46.0 / scale).max(1.0));
        Some(Pixels::from_rgba(w, h, blurred.into_raw()))
    })?
}

/// A small copy that covers a filmstrip cell at 2x, for the strip and the blurred backdrop.
pub fn thumbnail(pixels: &Pixels) -> Option<Pixels> {
    const COVER: f32 = 88.0;
    const LONGEST: f32 = 512.0;
    let shrink = |width: u32, height: u32, rgba: &[u8]| {
        let source = ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, rgba)?;
        let (w, h) = (width as f32, height as f32);
        let scale = (COVER / w.min(h)).min(LONGEST / w.max(h)).min(1.0);
        let side = |length: f32| ((length * scale).round() as u32).max(1);
        let small = imageops::thumbnail(&source, side(w), side(h));
        Some(Pixels::from_rgba(
            small.width(),
            small.height(),
            small.into_raw(),
        ))
    };
    // Raw frames can be read in place. GIF frames need a converted copy.
    match pixels.with_rgba(shrink) {
        Some(small) => small,
        None => {
            let (width, height, rgba) = pixels.to_rgba()?;
            shrink(width, height, &rgba)
        }
    }
}

pub struct Image {
    pub pixels: Pixels,
    pub svg: Option<Arc<usvg::Tree>>,
}

impl From<Pixels> for Image {
    fn from(pixels: Pixels) -> Self {
        Self { pixels, svg: None }
    }
}

impl Image {
    pub fn dimensions(&self) -> (f32, f32) {
        if let Some(tree) = &self.svg {
            return (tree.size().width(), tree.size().height());
        }
        let (w, h) = self.pixels.size();
        (w.max(1) as f32, h.max(1) as f32)
    }
}

pub fn decode(path: &Path) -> Result<Image, Box<dyn std::error::Error>> {
    let ext = extension(path);
    if matches!(ext.as_str(), "svg" | "svgz") {
        return decode_svg(path);
    }

    decode_raster(path, &ext).map(Image::from)
}

fn decode_raster(path: &Path, ext: &str) -> Result<Pixels, Box<dyn std::error::Error>> {
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    let format = reader.format();
    if format == Some(ImageFormat::Gif) {
        return decode_gif(path);
    }
    if format == Some(ImageFormat::Avif) || matches!(ext, "heic" | "heif") {
        return decode_heif(reader.into_inner());
    }

    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    Limits::default().reserve_buffer(width, height, ColorType::Rgba8)?;
    Limits::default().reserve(decoder.total_bytes())?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    if format == Some(ImageFormat::Hdr) {
        image.set_transfer_function(CicpTransferCharacteristics::Linear);
        image.apply_color_space(Cicp::SRGB, Default::default())?;
    }
    let rgba = image.into_rgba8();
    Ok(Pixels::from_rgba(
        rgba.width(),
        rgba.height(),
        rgba.into_raw(),
    ))
}

fn decode_gif(path: &Path) -> Result<Pixels, Box<dyn std::error::Error>> {
    // Fit wide or tall GIFs within Rune's texture limit without raising the pixel budget.
    let limits = ImageLimits::new()
        .with_max_source_side(u16::MAX.into())
        .with_stream_animations_over(64 * 1024 * 1024);

    // Latest already waits off the UI thread and wakes the viewer. Keeping Rune's
    // pixel handle lets the renderer schedule frames while the image is visible.
    let cache = ImageCache::new(Arc::new(|| {}));
    let gif = cache.file_scaled_with_limits(path, limits.max_side() as f32, 1.0, limits);
    gif.wait().map_err(Clone::clone)?;
    Ok(gif.pixels().clone())
}

fn decode_heif(file: std::io::BufReader<fs::File>) -> Result<Pixels, Box<dyn std::error::Error>> {
    let heif = LibHeif::new();
    let size = file.get_ref().metadata()?.len();
    let context = HeifContext::read_from_reader(Box::new(StreamReader::new(file, size)))?;
    let handle = context.primary_image_handle()?;
    Limits::default().reserve_buffer(handle.width(), handle.height(), ColorType::Rgba8)?;

    // Let libheif scale 10- and 12-bit samples to the full 8-bit display range.
    let mut options = DecodingOptions::new().ok_or("cannot allocate HEIF decoder options")?;
    options.set_convert_hdr_to_8bit(true);
    let image = heif.decode(&handle, ColorSpace::Rgb(RgbChroma::Rgba), Some(options))?;
    let plane = image
        .planes()
        .interleaved
        .ok_or("missing HEIF color plane")?;
    let row_len = plane.width as usize * 4;
    let mut rgba = Vec::with_capacity(row_len * plane.height as usize);
    for row in plane.data.chunks_exact(plane.stride) {
        rgba.extend_from_slice(&row[..row_len]);
    }
    Ok(Pixels::from_rgba(plane.width, plane.height, rgba))
}

fn decode_svg(path: &Path) -> Result<Image, Box<dyn std::error::Error>> {
    let fonts = usvg::FontdbResolver::system();
    let resolvers = usvg::Resolvers {
        font: &fonts,
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(&fs::read(path)?, &usvg::Options::default(), &resolvers)?;
    // A bounded preview for the filmstrip and the first frame, even for huge documents.
    let size = tree.size();
    let scale = 256.0 / size.width().max(size.height());
    let preview = svg_target(size.width() * scale, size.height() * scale);
    let pixels = render_svg(&tree, preview).ok_or("invalid SVG size")?;
    Ok(Image {
        pixels,
        svg: Some(Arc::new(tree)),
    })
}

pub fn svg_target(w: f32, h: f32) -> (u32, u32) {
    let limits = ImageLimits::new();
    let scale = (limits.max_side() as f32 / w.max(h))
        .min((limits.max_pixels() as f32 / (w * h)).sqrt())
        .min(1.0);
    let side = |v: f32| ((v * scale).round() as u32).max(1);
    (side(w), side(h))
}

pub fn render_svg(tree: &usvg::Tree, (width, height): (u32, u32)) -> Option<Pixels> {
    Limits::default()
        .reserve_buffer(width, height, ColorType::Rgba8)
        .ok()?;
    let mut canvas = tiny_skia::Pixmap::new(width, height)?;
    let size = tree.size();
    let transform = tiny_skia::Transform::from_scale(
        width as f32 / size.width(),
        height as f32 / size.height(),
    );
    resvg::render(tree, transform, &mut canvas.as_mut());
    Some(Pixels::from_rgba(width, height, canvas.take_demultiplied()))
}
