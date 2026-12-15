# xvrust

A from-scratch Rust image viewer with the look and feel of John Bradley's XV.
Native Wayland only: no X11 backend is compiled in, so it never runs under XWayland.

    cargo run --release -- ~/Pictures

The interface is drawn at a whole-number pixel scale picked from your display;
override it with `--scale 1` to `--scale 4`.

Right-click the image (or press `?`) for the controls window.

## Documentation

- [User guide](docs/user-guide.md): options, windows, mouse and keys
- [Developer notes](docs/development.md): how it is built and checked

## Layout

| Crate | Contents |
|---|---|
| `crates/xv-core` | decoding, encoding, pixel operations |
| `crates/xv-ui`   | every window and widget, drawn in software; no window-system code |
| `crates/xvr`     | the Wayland shell (`winit`; `softbuffer` or `wgpu`) |

`unsafe` is forbidden in all three, integer overflow checks stay on in release
builds, and decoders are memory-safe Rust with size limits.

    cargo test
    cargo clippy --all-targets -- -D warnings
    cargo run -p xv-ui --example screenshots -- shots image.png   # no display needed

## Installing

`packaging/install.sh` installs `xvr` with a menu entry and icon for your user,
so a file manager can offer it for pictures. It does not change any defaults.

## Using it

Name one file and the arrows walk its whole folder. Neighbouring pictures are
decoded ahead, so stepping through is immediate. Each picture opens with the
window at its own size (shrunk to suit the screen); `w` keeps the window fixed.

| | |
|---|---|
| right-click, `?` | controls window |
| Left, Right, space, backspace | next, previous file |
| `b` | thumbnail sidebar (Up and Down walk it) |
| Ctrl-`v` | visual schnauzer: the folder as thumbnails |
| wheel, `+` `-` | zoom about the pointer |
| touchpad, middle drag, arrows | pan when zoomed |
| `z` `1` | fit, one picture pixel per screen pixel |
| `f`, double-click | full screen |
| left drag | select a rectangle (crop, copy, clear, rotate, algorithms) |
| middle-click | pixel value |
| PageUp, PageDown | pages of a PDF or TIFF, frames of an animation (which otherwise plays) |
| `c` `u` `C` | crop, uncrop, autocrop |
| Ctrl-`z`, Ctrl-`y` | undo, redo |
| Ctrl-Delete | move the file to the trash |
| `w` | keep the window one size |
| Alt-`c` `x` `v` `d` | copy, cut, paste, clear |
| `e` `S` `P` `A` | colour editor, set size, pad, annotate |
| Ctrl-`l` `s` | load, save |
| Ctrl-`c` `t` `g` `p` | comments, text/hex view, grab, print |

Slideshow: `xvr --wait 5 [--wrap] [--random] DIR`.

Pictures with an embedded colour profile (most phone photos) are converted to
sRGB. CMYK profiles are not yet applied.

## Graphics

A GPU, where there is one, scales, zooms and pans the picture through Vulkan.
Nothing needs one: without a real GPU, after any GPU error, or with `--no-gpu`,
the CPU draws. The Info window (`i`) says which is in use. The colour editor and
dithered view are always drawn by the CPU.

Tested on Intel Iris Pro (Haswell). NVIDIA and Apple Silicon (under Asahi Linux)
use the same code but have not been tried.

## Formats

**Read, inside the program:**

- Current: PNG, JPEG, GIF, TIFF, WebP, AVIF, JPEG XL, JPEG 2000, SVG, PDF,
  PSD/PSB, ICNS, ICO, BMP, DDS, OpenEXR, Radiance HDR, QOI, farbfeld, PNM, Targa
- XV's era: XBM, XPM, PCX, Sun raster, SGI, IFF ILBM, FITS, PM, Utah RLE, G3
  fax, HIPS, PDS, VICAR, WBMP, MacPaint, ZX Spectrum screens
- Any of these inside gzip, bzip2, xz or zstd

**Read, with an extra program** (run sandboxed with `bwrap` when present):

| Format | Install |
|---|---|
| HEIC, tiled AVIF | `libheif-examples` |
| camera RAW | `libraw-bin` |
| PostScript, EPS | `ghostscript` |

**Write:** PNG, JPEG, GIF, TIFF, WebP, BMP, PGM/PPM, Targa, QOI, PostScript,
XBM, XPM, PM, Sun raster, FITS, SGI, PCX.

Tested against real or independently generated files: PNG-family basics, AVIF,
JPEG XL, PDF, PostScript, PSD, SVG, ICNS, XBM and XPM. The other old formats are
tested with small hand-built files. JPEG 2000, HEIC and camera RAW have not been
tested with a real file.

The AV1 decoder (`re_rav1d`) and several other dependencies use `unsafe`
internally; the rule below covers this project's own code.

## Not done

- FLmask, and XV's MAG, MAKI, PIC, PIC2, PI and Photo CD formats.
- "Root" display modes: Wayland does not let ordinary programs draw on the
  desktop. Screen grab uses `grim` and `slurp`, printing uses `lp`; neither has
  been exercised on real hardware.
- Most of XV's command-line options.

## Credits and provenance

Window geometry, colours and key bindings follow XV, taken from reading its
source; no XV code is used. This is therefore not a "clean room"
reimplementation in the legal sense.

The XV logo, copyright lettering and start-up picture are John Bradley's own
artwork, converted by `tools/gen_original_art.py`. They are under XV's licence
(`crates/xv-ui/assets/xv-original/LICENSE`): XV is shareware for personal use,
and that licence restricts distribution. Get the author's permission, or
replace the artwork, before publishing this. The button logo is XV's plain icon,
not the "UNREGISTERED" one, which the licence expects of distributed copies.
The other icons are new.

The bitmap fonts are Adobe Helvetica 12 and misc-fixed 6x13 from the X11 font
packages; see `crates/xv-ui/assets/FONT-LICENSES.txt`.

No licence has been chosen for this code yet.
