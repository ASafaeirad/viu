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
| Zoom in or out | `+` or `-`, mouse wheel, or pinch |
| Reset zoom | 0 |
| Quit | Esc or Q |

Each image starts centered and shrinks to fit if needed. The percentage shows the displayed size relative to the original pixels. Wheel zoom follows the pointer.

## Image formats

- JPEG (jpg, jpeg, jpe, jfif), PNG, APNG, GIF, WebP, AVIF, HEIC, HEIF, JPEG XL (jxl)
- SVG, SVGZ, BMP, ICO, TIFF (tif, tiff), TGA, QOI, DDS, HDR, EXR
- PBM, PGM, PPM, PNM, PAM, farbfeld (ff)

Extensions are case-insensitive. Animated GIFs play automatically. For GIFs wider or taller than 8,192 pixels, Viu scales the longest side to 8,192 pixels and uses that size for 100% zoom. Other animated and multi-image files show the first frame or primary image.

## Build and install

Use Rust 1.99 with Cargo, a C toolchain, pkg-config, and libheif 1.17 or newer with development headers. AVIF and HEIC need AV1 and HEVC decoders in libheif. The file picker uses the XDG desktop portal. A file or folder argument works without the portal.

```sh
cargo build --release --locked
cargo test --locked
```

To add Viu to your desktop's **Open With** menu, put the binary on your desktop session's PATH and install the launcher. For a user account with `~/.local/bin` on PATH, run

```sh
install -Dm755 target/release/viu ~/.local/bin/viu
install -Dm644 viu.desktop ~/.local/share/applications/viu.desktop
update-desktop-database ~/.local/share/applications
```
