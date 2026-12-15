# Developer notes

## Building and checking

    cargo build --release          # the program is target/release/xvr
    cargo fmt --all --check
    cargo clippy --all-targets --locked -- -D warnings
    cargo test --locked

CI (`.github/workflows`) runs the last three. The GPU tests run on each real
adapter and do nothing where there is none, as on a CI runner.

To draw the interface to image files without a display:

    cargo run -p xv-ui --example screenshots -- shots image.png

## How it fits together

    xvr    Wayland windows, input, getting pixels to the screen
     └ xv-ui    all behaviour and drawing, into plain pixel buffers
        └ xv-core    decoding, encoding, pixel operations

`xv-ui` knows nothing about the window system. `xvr` sends it `Event`s through
`App::handle`, asks `App::render` for a `Canvas` per window, and calls
`App::tick` for timed work. Put behaviour in `xv-ui`, where tests can reach it.

### Decoding

`xv_core::load` picks a decoder in `crates/xv-core/src/formats`. Formats with no
suitable Rust decoder go to an outside program (`external.rs`), run on a private
copy of the file, with a time limit, and inside `bwrap` when it is installed.
`MAX_PIXELS` and `MAX_FILE` in `io.rs` bound what a file can make us allocate.

`loader.rs` decodes on background threads and reads neighbouring files ahead.

### Drawing

The interface is drawn by the CPU at a whole-number scale. Pictures are drawn at
one picture pixel per screen pixel.

With a GPU, the canvas carries the picture as a separate `Layer` and marks where
it shows with `HOLE` pixels; `gpu.rs` and `gpu.wgsl` scale the layer and lay the
interface over it. Without one, `softbuffer` copies the finished canvas. Both
must look the same, and `gpu.rs` has tests comparing them.

Two driver limits shape `gpu.rs`:

- wgpu's OpenGL backend cannot make a surface on some Wayland setups, so Vulkan
  is preferred.
- Mesa's Haswell Vulkan driver is hidden unless non-conformant adapters are
  allowed, and they are.

### Window sizes

Some desktops remember window sizes and push them back on open and on focus
changes. `guard.rs` refuses a single jump in size and accepts a run of changing
sizes, which is what dragging a border produces. Check changes here on a real
compositor.

## Rules

- No `unsafe` code (`unsafe_code = "forbid"`). Dependencies may use it.
- Integer overflow checks stay on in release builds.
- XV's look and behaviour are the point. Change them only on purpose.

## Art and fonts

`tools/gen_original_art.py` and `tools/gen_fonts.py` regenerate the embedded
artwork and bitmap fonts. See "Credits and provenance" in the README for their
licences.
