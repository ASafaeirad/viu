<p align="center">
  <img src="icon.svg" width="88" height="88" alt="">
</p>
<h1 align="center">Viu</h1>
<p align="center">A simple image viewer for Linux.</p>

<p align="center">
  <img src="docs/viu.png" alt="Viu showing a poster against a blurred background, with thumbnails and zoom controls along the bottom">
</p>

## Supported formats

- JPEG (JPG, JFIF, JPE), PNG, APNG, GIF, WebP, AVIF, HEIF, HEIC, JPEG XL (JXL)
- SVG, SVGZ, BMP, ICO, TIFF (TIF), TGA, QOI, DDS, HDR, OpenEXR (EXR)
- PBM, PGM, PPM, PNM, PAM, farbfeld (FF)

Animated GIFs play automatically. Other animations show only the first frame.

## Development prerequisites

- Linux
- Rust 1.99.0 with Cargo
- A C compiler such as GCC or Clang
- `pkg-config`
- libheif 1.17 or newer with development headers

For formatting and code checks, use `rustfmt` and Clippy. If you use rustup, it installs both with the project's Rust toolchain.

## Build from source

The Rune app lives in `src/`. It uses the local [`viu-core`](core/) crate for gallery navigation, image decoding, thumbnails and zoom.

Cargo downloads [Rune](https://github.com/anomalyco/rune) and the other dependencies on the first build. From the project folder, check the libheif version, build Viu and run the tests.

```sh
pkg-config --modversion libheif
cargo build --release --locked
cargo test --locked
```

Run Viu without installing it. Pass a file or folder, or leave out the path to open the file picker.

```sh
./target/release/viu ~/Pictures
```

Use the arrow keys to browse, scroll to zoom, drag to pan, and double-click to switch between the starting size and 2× zoom. Press `F` for Auto/Fit, `0` to reset zoom, `Delete` to ask before permanently deleting the current image, and `Q` or Escape to quit.

The file picker uses the XDG desktop portal. For AVIF and HEIC, libheif needs AV1 and HEVC decoders, respectively.

## Local install

Install `xdg-user-dirs`, `xdg-utils` and `desktop-file-utils` alongside the build tools. Run the installer as your regular user.

```sh
./install.sh
```

The script builds Viu, installs it in `~/.local/bin`, adds an app menu entry and a desktop shortcut, and **sets Viu as your default image viewer**.

To install just the program and keep your current defaults, run this after building.

```sh
install -Dm755 target/release/viu ~/.local/bin/viu
```

If `~/.local/bin` is on your `PATH`, run `viu ~/Pictures` from any folder.
