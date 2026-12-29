use std::{error::Error, fs::File, io::BufReader, path::Path, sync::Arc};

use gpui::RenderImage;
use image::{AnimationDecoder, Frame, ImageDecoder, RgbaImage, codecs::gif::GifDecoder};
use viu_core::{Decoded, Tree, blurred_backdrop, decode, thumbnail};

pub type Texture = Arc<RenderImage>;

pub struct Photo {
    pub image: Texture,
    pub opaque: bool,
    pub overview: Option<Texture>,
    pub backdrop: Option<Texture>,
    pub dimensions: (f32, f32),
    pub svg: Option<Arc<Tree>>,
}

impl Photo {
    /// Select the reduced texture only when it covers every physical pixel.
    pub fn texture_at(&self, width: f32, height: f32) -> Texture {
        self.overview
            .as_ref()
            .filter(|preview| {
                let size = preview.size(0);
                width <= size.width.0 as f32 && height <= size.height.0 as f32
            })
            .unwrap_or(&self.image)
            .clone()
    }
}

fn texture(mut frames: Vec<Frame>) -> Texture {
    // GPUI uploads BGRA, including for animated frames.
    for frame in &mut frames {
        for pixel in frame.buffer_mut().pixels_mut() {
            pixel.0.swap(0, 2);
        }
    }
    Arc::new(RenderImage::new(frames))
}

pub fn still(data: RgbaImage) -> Texture {
    texture(vec![Frame::new(data)])
}

fn gif(path: &Path, animate: bool) -> Result<Vec<Frame>, Box<dyn Error>> {
    let decoder = GifDecoder::new(BufReader::new(File::open(path)?))?;
    let (w, h) = decoder.dimensions();
    // GPUI retains the complete animation. Fall back to the poster frame
    // when the decoded frames would exceed the memory budget.
    let bytes = u64::from(w) * u64::from(h) * 4;
    let limit = (256 * 1024 * 1024_u64).checked_div(bytes).unwrap_or(0);
    if limit == 0 {
        return Err("Invalid or oversized GIF".into());
    }
    let mut frames = Vec::new();
    for frame in decoder.into_frames() {
        if frames.len() as u64 == limit {
            frames.truncate(1);
            break;
        }
        frames.push(frame?);
        if !animate {
            break;
        }
    }
    if frames.is_empty() {
        return Err("Empty GIF".into());
    }
    Ok(frames)
}

fn small(data: &RgbaImage) -> Option<RgbaImage> {
    thumbnail(data.width(), data.height(), data)
}

pub fn thumb(path: &Path) -> Option<Texture> {
    let pixels = match decode(path).ok()? {
        Decoded::Gif => gif(path, false).ok()?.pop()?.into_buffer(),
        Decoded::Raster(data) | Decoded::Svg { preview: data, .. } => data,
    };
    small(&pixels).map(still)
}

pub fn load(path: &Path) -> Result<(Photo, Option<Texture>), Box<dyn Error>> {
    let (frames, svg) = match decode(path)? {
        Decoded::Gif => (gif(path, true)?, None),
        Decoded::Raster(data) => (vec![Frame::new(data)], None),
        Decoded::Svg { preview, tree } => (vec![Frame::new(preview)], Some(tree)),
    };
    Ok(prepare(frames, svg))
}

pub fn prefetch(path: &Path, max_bytes: u64) -> Option<(Photo, Option<Texture>)> {
    let data = viu_core::prefetch(path, max_bytes)?;
    Some(prepare(vec![Frame::new(data)], None))
}

fn prepare(frames: Vec<Frame>, svg: Option<Arc<Tree>>) -> (Photo, Option<Texture>) {
    let data = frames[0].buffer();
    let dimensions = match &svg {
        Some(tree) => (tree.size().width(), tree.size().height()),
        None => (data.width() as f32, data.height() as f32),
    };
    let opaque = frames.len() == 1 && svg.is_none() && data.pixels().all(|pixel| pixel[3] == 255);
    // A reduced level for zoomed-out views limits upload bandwidth and
    // averages high-frequency detail before the GPU's bilinear sampling.
    let longest = data.width().max(data.height());
    let overview = (opaque && longest > 1024).then(|| {
        let factor = longest.div_ceil(2048).max(2);
        still(image::imageops::thumbnail(
            data,
            data.width().div_ceil(factor),
            data.height().div_ceil(factor),
        ))
    });
    let thumb = small(data);
    let backdrop = thumb
        .as_ref()
        .and_then(|t| blurred_backdrop(t.width(), t.height(), t, (1220., 920.)))
        .map(still);
    (
        Photo {
            image: texture(frames),
            opaque,
            overview,
            backdrop,
            dimensions,
            svg,
        },
        thumb.map(still),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Delay, Rgba, codecs::gif::GifEncoder};

    #[test]
    fn reduced_texture_never_upscales_or_replaces_the_original() {
        let data = RgbaImage::from_pixel(1200, 100, Rgba([10, 20, 30, 255]));
        let (photo, _) = prepare(vec![Frame::new(data)], None);
        let small = photo.overview.as_ref().unwrap();
        assert!(Arc::ptr_eq(&photo.texture_at(600., 50.), small));
        assert!(Arc::ptr_eq(&photo.texture_at(601., 50.), &photo.image));
        assert!(Arc::ptr_eq(&photo.texture_at(600., 51.), &photo.image));
        assert_eq!(photo.dimensions, (1200., 100.));
    }

    #[test]
    fn transparent_pixels_keep_the_original_texture() {
        let mut data = RgbaImage::from_pixel(1200, 100, Rgba([10, 20, 30, 255]));
        data.put_pixel(1, 1, Rgba([10, 20, 30, 0]));
        let (photo, _) = prepare(vec![Frame::new(data)], None);
        assert!(!photo.opaque);
        assert!(photo.overview.is_none());
    }

    #[test]
    fn converts_to_bgra_without_mutating_alpha() {
        let data = RgbaImage::from_pixel(1, 1, Rgba([10, 20, 30, 40]));
        assert_eq!(still(data).as_bytes(0).unwrap(), &[30, 20, 10, 40]);
    }

    #[test]
    fn gif_keeps_frame_delays_and_uses_a_still_thumbnail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("animation.gif");
        let frames = [([255, 0, 0, 255], 80), ([0, 0, 255, 255], 120)].map(|(color, ms)| {
            Frame::from_parts(
                RgbaImage::from_pixel(2, 2, Rgba(color)),
                0,
                0,
                Delay::from_numer_denom_ms(ms, 1),
            )
        });
        GifEncoder::new(File::create(&path).unwrap())
            .encode_frames(frames)
            .unwrap();
        let (photo, preview) = load(&path).unwrap();
        assert_eq!(photo.image.frame_count(), 2);
        assert!(!photo.opaque);
        assert!(photo.overview.is_none());
        assert!(prefetch(&path, 1024 * 1024).is_none());
        assert_eq!(photo.image.delay(1), Delay::from_numer_denom_ms(120, 1));
        assert_eq!(&photo.image.as_bytes(1).unwrap()[..4], &[255, 0, 0, 255]);
        assert_eq!(preview.unwrap().frame_count(), 1);
        assert_eq!(thumb(&path).unwrap().frame_count(), 1);
    }

    #[test]
    fn svg_keeps_intrinsic_size_and_transparency() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.svg");
        std::fs::write(&path,r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="16"><circle cx="8" cy="8" r="4"/></svg>"#).unwrap();
        let (photo, _) = load(&path).unwrap();
        assert_eq!(photo.dimensions, (32., 16.));
        assert!(photo.svg.is_some());
        assert!(photo.backdrop.is_none());
    }
}
