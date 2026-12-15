# User guide

xvrust shows pictures and walks folders of them, with the windows and keys of
John Bradley's XV. It needs a Wayland desktop.

## Starting

    xvr ~/Pictures            # every picture in a folder
    xvr photo.jpg             # one picture; the arrows walk its folder
    xvr a.png b.png c.png     # just these

| Option | Effect |
|---|---|
| `--wait SECONDS` | slideshow, 1 to 3600 seconds a picture |
| `--wrap` | with `--wait`, start again after the last file |
| `--random` | shuffle the files |
| `--scale 1..4` | pixel size of the interface (default follows the display) |
| `--no-gpu` | draw with the CPU |

A folder is read one level deep, in natural order (`2` before `10`). Only files
with a recognised extension are listed.

## Windows

| Window | Opened by |
|---|---|
| picture | on start |
| controls (file list, buttons, menus) | right-click the picture, or `?` |
| thumbnail sidebar (inside the picture window) | `b` |
| visual schnauzer (folder as thumbnails) | Ctrl-`v` |
| load, save | Ctrl-`l`, Ctrl-`s` |
| information, camera data, what is drawing | `i` |
| colour editor | `e` |

Closing the picture window leaves the controls open. The program ends when both
are closed, or with `q`.

The picture window takes the shape of each picture, up to a little over half of
the screen's width and 70% of its height. It stays as it is while the sidebar is
open, in full screen, when maximised, or after `w`.

## Mouse

On the picture:

| Action | Effect |
|---|---|
| right-click | show or hide the controls |
| left drag | select a rectangle |
| double-click | full screen |
| middle-click | position and colour of a pixel |
| middle drag | pan when zoomed |
| wheel | zoom about the pointer |
| touchpad scroll | pan when zoomed |
| Ctrl + touchpad scroll | zoom |

Over the sidebar, a click shows that file and the wheel scrolls the thumbnails.
In the schnauzer, a double-click opens a picture or a folder.

## Keys

These work in the picture window and the controls window.

### Moving between files

| Key | Effect |
|---|---|
| space, Right | next file |
| Backspace, Left | previous file |
| Up, Down | previous, next, with the sidebar open |
| PageUp, PageDown | pages of a PDF or TIFF, frames of an animation |

The Left, Right, Up and Down entries apply to the picture window. When zoomed,
they pan.

### Viewing

| Key | Effect |
|---|---|
| `+` `-` | zoom in, out |
| `z`, `0` | fit the window |
| `1` | one picture pixel to one screen pixel |
| `f`, F11 | full screen |
| Escape | drop the selection, then the zoom, then full screen |
| `w` | keep the window one size |
| `b` | thumbnail sidebar |
| `r` `d` `s` | raw, dithered, smooth display |
| Alt-`8` | switch between 8-bit and 24-bit mode |

### Size and shape

| Key | Effect |
|---|---|
| `n` | normal size |
| `m` `M` | largest size; largest keeping the shape |
| `>` `<` | double, half |
| `.` `,` | 10% larger, smaller |
| `a` `4` `I` | restore shape, 4x3, whole-number expansion |
| `S` | set an exact size |
| `t` `T` | rotate clockwise, anticlockwise |
| `h` `v` | mirror left-right, top-bottom |

### Editing

Editing changes what is on screen. The file changes only when you save.

| Key | Effect |
|---|---|
| `c` `u` `C` | crop to the selection, uncrop, crop away plain borders |
| Ctrl-`z` | undo |
| Ctrl-`y`, Ctrl-`Z` | redo |
| Alt-`u` | undo all algorithms |
| Alt-`c` `x` `v` `d` | copy, cut, paste, clear the selection |
| `P` `A` | pad, annotate |
| `e` | colour editor |
| Alt-`b` `s` `e` `m` | blur, sharpen, edge detect, emboss |
| Alt-`o` `p` `S` `k` | oil painting, pixelize, spread, despeckle |
| Alt-`B` | blend |
| Alt-`t` `T` | rotate the selection: copy, clear |

### Files and the rest

| Key | Effect |
|---|---|
| Ctrl-`l`, Ctrl-`s` | load, save |
| Delete | ask: remove from the list, or move to the trash |
| Ctrl-Delete | move to the trash without asking |
| Ctrl-`c`, Ctrl-`t` | comments, text/hex view |
| Ctrl-`g`, Ctrl-`p` | grab the screen, print |
| Ctrl-`v` | visual schnauzer |
| Ctrl-`a` | about |
| `i` | information |
| `q`, Ctrl-`q` | quit |

In the schnauzer the arrows move, Enter opens, PageUp and PageDown scroll, and
Escape or `q` closes it.

## Extra programs

All are optional. See the README for those that add file formats.

| For | Program |
|---|---|
| grabbing the screen | `grim`, and `slurp` to pick a region |
| printing | `lp` |

## Problems

- **It does not start.** It needs a Wayland session; it will not run on X11.
- **A warning about Haswell Vulkan at start-up.** It comes from the graphics
  driver. If the picture looks wrong, use `--no-gpu`.
- **Text is too small or large.** Use `--scale`.
- **The window opens at an old size.** Some desktops restore remembered sizes.
  xvrust asks for its own size again.
