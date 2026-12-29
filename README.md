# Viu

A small Linux image viewer built with Rust and [Rune](https://github.com/anomalyco/rune).

```sh
cargo run --release --locked -- ~/Pictures/photo.avif
```

Pass a file to start there, or a folder to start at its first image. With no argument, Viu opens the desktop file picker. Navigation stays in the same folder, sorts numbers naturally, and wraps at both ends.

| Action | Controls |
| --- | --- |
| Previous image | ← or ↑ |
| Next image | → or ↓ |
| Go to an image | Click its thumbnail |
| Zoom in or out | `+` or `-`, mouse wheel, or pinch |
| Zoom to 200% or back | Double-click |
| Move a zoomed image | Drag |
| Switch between Auto and Fit | `F`, or click Auto or Fit |
| Reset zoom to the selected mode | `0`, or click the percentage |
| Permanently delete the current file | Delete key or trash icon, then Enter to confirm. Tab or ←/→ changes focus. Esc cancels. |
| Quit | Esc or Q |

Auto is the default. It shrinks large images to fit the window and shows smaller images at actual size. Fit also enlarges small images to fill the available space. Viu remembers your choice in `$XDG_STATE_HOME/viu/zoom` (usually `~/.local/state/viu/zoom`).

Each image appears over a blurred copy of itself. Images with transparency get a plain dark background instead. Zoom runs up to 400% of the selected mode’s starting size. Wheel zoom and double-click follow the pointer.

The controls and pointer hide after two seconds without input. Moving the pointer or pressing a shortcut brings them back. Hovering over a thumbnail shows its file name, and the wheel scrolls the thumbnails.

## Image formats

- JPEG (jpg, jpeg, jpe, jfif), PNG, APNG, GIF, WebP, AVIF, HEIC, HEIF, JPEG XL (jxl)
- SVG, SVGZ, BMP, ICO, TIFF (tif, tiff), TGA, QOI, DDS, HDR, EXR
- PBM, PGM, PPM, PNM, PAM, farbfeld (ff)

Extensions are case-insensitive. Animated GIFs play automatically. For GIFs wider or taller than 8,192 pixels, Viu scales the longest side to 8,192 pixels. Other animated and multi-image files show the first frame or primary image.

## Build and test

Use Rust 1.99 with Cargo, a C toolchain, pkg-config, and libheif 1.17 or newer with development headers. AVIF and HEIC need AV1 and HEVC decoders in libheif. The file picker uses the XDG desktop portal. A file or folder argument works without the portal.

```sh
cargo build --release --locked
cargo test --locked
```
