use rune::{ImageCache, ImageLimits, Pixels};
use std::{path::Path, sync::Arc};
use viu_core::{Decoded, Tree};
pub use viu_core::{EXTENSIONS, Gallery, svg_target};

fn pixels(image: image::RgbaImage) -> Pixels {
    Pixels::from_rgba(image.width(), image.height(), image.into_raw())
}

pub fn blurred_backdrop(thumb: &Pixels, size: (f32, f32)) -> Option<Pixels> {
    thumb.with_rgba(|w, h, data| viu_core::blurred_backdrop(w, h, data, size).map(pixels))?
}

pub fn thumbnail(image: &Pixels) -> Option<Pixels> {
    let shrink = |w, h, data: &[u8]| viu_core::thumbnail(w, h, data).map(pixels);
    image.with_rgba(shrink).unwrap_or_else(|| {
        let (w, h, data) = image.to_rgba()?;
        shrink(w, h, &data)
    })
}

pub fn render_svg(tree: &Tree, size: (u32, u32)) -> Option<Pixels> {
    viu_core::render_svg(tree, size).map(pixels)
}

pub struct Image {
    pub pixels: Pixels,
    pub svg: Option<Arc<Tree>>,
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
    match viu_core::decode(path)? {
        Decoded::Gif => decode_gif(path).map(Image::from),
        Decoded::Raster(data) => Ok(pixels(data).into()),
        Decoded::Svg { preview, tree } => Ok(Image {
            pixels: pixels(preview),
            svg: Some(tree),
        }),
    }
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
