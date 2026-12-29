#![forbid(unsafe_code)]

mod gallery;
mod zoom;

use gallery::extension;
pub use gallery::{EXTENSIONS, Gallery};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::RgbaImage;
use image::metadata::{Cicp, CicpTransferCharacteristics, Orientation};
use image::{
    ColorType, DynamicImage, ImageBuffer, ImageDecoder, ImageFormat, ImageReader, Limits, Rgba,
    imageops,
};
use libheif_rs::{ColorSpace, DecodingOptions, HeifContext, LibHeif, RgbChroma, StreamReader};
use resvg::{tiny_skia, usvg};

pub use jxl_oxide::integration::register_image_decoding_hook;
pub use usvg::Tree;
pub use zoom::*;

/// Skip the backdrop when it would show through transparent pixels.
pub fn blurred_backdrop(w: u32, h: u32, rgba: &[u8], size: (f32, f32)) -> Option<RgbaImage> {
    if rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 255) {
        return None;
    }
    // Convert the former 46 px blur to thumbnail pixels at the initial Fill scale.
    let scale = (size.0 / w as f32).max(size.1 / h as f32);
    let source = ImageBuffer::<Rgba<u8>, _>::from_raw(w, h, rgba.to_vec())?;
    let blurred = imageops::fast_blur(&source, (46.0 / scale).max(1.0));
    Some(blurred)
}

/// Cover a filmstrip cell at 2× without making panoramas arbitrarily wide.
pub fn thumbnail(width: u32, height: u32, rgba: &[u8]) -> Option<RgbaImage> {
    let source = ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, rgba)?;
    let (w, h) = thumbnail_size(width, height);
    Some(imageops::thumbnail(&source, w, h))
}

fn thumbnail_size(width: u32, height: u32) -> (u32, u32) {
    const COVER: f32 = 88.0;
    const LONGEST: f32 = 512.0;
    let (w, h) = (width as f32, height as f32);
    let scale = (COVER / w.min(h)).min(LONGEST / w.max(h)).min(1.0);
    let side = |length: f32| ((length * scale).round() as u32).max(1);
    (side(w), side(h))
}

/// A smaller upload for large opaque stills. Both viewers keep the original
/// for displays and zoom levels that need more physical pixels.
pub fn overview(data: &RgbaImage) -> Option<RgbaImage> {
    let longest = data.width().max(data.height());
    if longest <= 1024 {
        return None;
    }
    let factor = longest.div_ceil(2048).max(2);
    Some(imageops::thumbnail(
        data,
        data.width().div_ceil(factor),
        data.height().div_ceil(factor),
    ))
}

/// Animated frames are handled by each renderer's playback implementation.
pub enum Decoded {
    Gif,
    Raster(RgbaImage),
    Svg { preview: RgbaImage, tree: Arc<Tree> },
}

pub fn decode(path: &Path) -> Result<Decoded, Box<dyn std::error::Error>> {
    decode_with(path, DynamicImage::into_rgba8)
}

/// Resize RGB photos before expanding to RGBA. A filmstrip cell should
/// not need a second full-resolution buffer. GIFs still use the app decoder.
pub fn decode_thumbnail(path: &Path) -> Result<Option<RgbaImage>, Box<dyn std::error::Error>> {
    let small = |image: DynamicImage| {
        let (w, h) = thumbnail_size(image.width(), image.height());
        match image {
            DynamicImage::ImageRgb8(rgb) => {
                DynamicImage::ImageRgb8(imageops::thumbnail(&rgb, w, h)).into_rgba8()
            }
            other => imageops::thumbnail(&other.into_rgba8(), w, h),
        }
    };
    Ok(match decode_with(path, small)? {
        Decoded::Gif => None,
        Decoded::Raster(data) => Some(data),
        Decoded::Svg { preview, .. } => Some(small(DynamicImage::ImageRgba8(preview))),
    })
}

fn decode_with(
    path: &Path,
    raster: fn(DynamicImage) -> RgbaImage,
) -> Result<Decoded, Box<dyn std::error::Error>> {
    let ext = extension(path);
    if matches!(ext.as_str(), "svg" | "svgz") {
        return decode_svg(path);
    }

    let reader = ImageReader::open(path)?.with_guessed_format()?;
    let format = reader.format();
    if format == Some(ImageFormat::Gif) {
        return Ok(Decoded::Gif);
    }
    if format == Some(ImageFormat::Avif) || matches!(ext.as_str(), "heic" | "heif") {
        return decode_heif(reader.into_inner())
            .map(|data| Decoded::Raster(raster(DynamicImage::ImageRgba8(data))));
    }

    decode_raster(reader, Limits::default()).map(|image| Decoded::Raster(raster(image)))
}

/// Decode common stills within a smaller budget for speculative reads.
/// The normal selection path remains available if this skips an image.
pub fn prefetch(path: &Path, max_bytes: u64) -> Option<RgbaImage> {
    let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)
    ) {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_alloc = Some(max_bytes);
    decode_raster(reader, limits)
        .ok()
        .map(DynamicImage::into_rgba8)
}

/// One adjacent still, including the renderer's display and filmstrip data.
pub struct Prepared<T> {
    path: PathBuf,
    metadata: fs::Metadata,
    pub value: T,
}

impl<T> Prepared<T> {
    pub fn new(path: PathBuf, prepare: impl FnOnce(RgbaImage) -> T) -> Option<Self> {
        const LIMIT: u64 = 32 * 1024 * 1024;
        let metadata = fs::metadata(&path).ok()?;
        if !metadata.is_file() || metadata.len() > LIMIT {
            return None;
        }
        let value = prepare(prefetch(&path, LIMIT)?);
        Some(Self {
            path,
            metadata,
            value,
        })
    }

    pub fn matches(&self, path: &Path) -> bool {
        let stamp = |m: &fs::Metadata| (m.dev(), m.ino(), m.len(), m.ctime(), m.ctime_nsec());
        self.path == path
            && fs::metadata(path).is_ok_and(|now| stamp(&now) == stamp(&self.metadata))
    }
}

fn decode_raster(
    mut reader: ImageReader<std::io::BufReader<fs::File>>,
    limits: Limits,
) -> Result<DynamicImage, Box<dyn std::error::Error>> {
    let format = reader.format();
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    limits
        .clone()
        .reserve_buffer(width, height, ColorType::Rgba8)?;
    limits.clone().reserve(decoder.total_bytes())?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    if format == Some(ImageFormat::Hdr) {
        image.set_transfer_function(CicpTransferCharacteristics::Linear);
        image.apply_color_space(Cicp::SRGB, Default::default())?;
    }
    Ok(image)
}

fn decode_heif(
    file: std::io::BufReader<fs::File>,
) -> Result<RgbaImage, Box<dyn std::error::Error>> {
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
    RgbaImage::from_raw(plane.width, plane.height, rgba).ok_or_else(|| "invalid HEIF plane".into())
}

fn decode_svg(path: &Path) -> Result<Decoded, Box<dyn std::error::Error>> {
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
    Ok(Decoded::Svg {
        preview: pixels,
        tree: Arc::new(tree),
    })
}

pub fn svg_target(w: f32, h: f32) -> (u32, u32) {
    // Keep both dimensions within the 8192 × 8192 texture budget.
    let scale = (8192.0 / w.max(h)).min(1.0);
    let side = |v: f32| ((v * scale).round() as u32).max(1);
    (side(w), side(h))
}

pub fn render_svg(tree: &usvg::Tree, (width, height): (u32, u32)) -> Option<RgbaImage> {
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
    RgbaImage::from_raw(width, height, canvas.take_demultiplied())
}
