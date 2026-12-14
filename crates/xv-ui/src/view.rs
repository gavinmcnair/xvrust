//! The image window.

use std::sync::LazyLock;

use std::sync::Arc;

use xv_core::{ops, resample, Filter, Image, Rect, Region};

use crate::app::{App, Cmd, Display, Place};
use crate::canvas::{Area, Canvas, Layer, BG, FG, FONT, HOLE, LO, MONO, WHITE};
use crate::files::Clicks;
use crate::original_art;
use crate::{Button, Event, Key};

/// Magnification chosen by the user, and the picture point kept central.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Zoom {
    /// Screen pixels per picture pixel.
    pub scale: f64,
    pub cx: f64,
    pub cy: f64,
}

const MAX_ZOOM: f64 = 64.0;

/// What the cached rendering was made from.
type Rendered = (u64, Place, (i64, i64));

#[derive(Default)]
pub(crate) struct View {
    /// Selected rectangle, in image coordinates.
    pub selection: Option<Rect>,
    pub zoom: Option<Zoom>,
    anchor: Option<(u32, u32)>,
    /// Where a middle-button drag was last, and whether it has moved.
    drag: Option<(i32, i32, bool)>,
    pointer: (i32, i32),
    clicks: Clicks,
    cache: Option<(Rendered, Image)>,
    /// The 8-bit version of the picture, which is slow to make.
    reduced: Option<(u64, Arc<Image>)>,
    /// Where the current popup's buttons were last drawn.
    pub popup_buttons: Vec<Area>,
}

/// XV's own start-up picture (see `assets/xv-original/LICENSE`).
static STARTUP: LazyLock<Option<Image>> = LazyLock::new(|| {
    xv_core::load_bytes(include_bytes!("../assets/xv-original/startup.ppm"), "")
        .ok()
        .map(|l| (*l.image).clone())
});

const GOLD: u32 = 0xF8B878;

fn draw_startup(c: &mut Canvas) {
    c.fill(0, 0, c.width(), c.height(), FG);
    let Some(img) = STARTUP.as_ref() else { return };
    let x = (c.width() - img.width() as i32) / 2;
    let y = (c.height() - img.height() as i32) / 2;
    c.image(x, y, img);

    // Lettering is laid over the picture with a drop shadow, as XV does.
    let cx = x + 240;
    let notice = original_art::XV_COPYRIGHT;
    let half = notice.first().map_or(0, |r| r.len() as i32 / 2);
    let top = y + 203 - notice.len() as i32 / 2;
    c.art(cx - half + 1, top + 1, notice, FG, false);
    c.art(cx - half, top, notice, GOLD, false);
    for (dy, ink, line) in [
        (
            227,
            GOLD,
            concat!("xvrust ", env!("CARGO_PKG_VERSION"), ", a Rust rewrite"),
        ),
        (245, GOLD, "Press <right> mouse button for menu."),
    ] {
        let left = cx - MONO.width(line) / 2;
        c.text_in(&MONO, left + 1, y + dy + 1, line, FG, false);
        c.text_in(&MONO, left, y + dy, line, ink, false);
    }
}

/// A small raised label, as XV draws them, at `ui` times its natural size.
fn badge(c: &mut Canvas, text: &str, ui: i32, inset: i32) {
    let (w, h) = (FONT.width(text) + 16, FONT.height() + 8);
    let mut b = Canvas::new(w as u32, h as u32);
    b.fill(0, 0, w, h, BG);
    b.rect(0, 0, w - 1, h - 1, FG);
    b.bevel(1, 1, w - 3, h - 3, 2, true);
    b.text(8, 4 + FONT.ascent, text);
    let (left, top) = (inset + 6 * ui, c.height() - (h + 6) * ui);
    for y in 0..h {
        for x in 0..w {
            let ink = b.pixels()[(y * w + x) as usize];
            c.fill(left + x * ui, top + y * ui, ui, ui, ink);
        }
    }
}

impl App {
    pub(crate) fn draw_view(&mut self, c: &mut Canvas) {
        let (w, h) = (c.width(), c.height());
        if self.picture.is_none() {
            draw_startup(c);
            if let Some(name) = self.loading() {
                badge(c, &format!("Loading {name}..."), self.ui_scale as i32, 0);
            }
            return;
        }
        let at = self.placement(w as u32, h as u32);
        let side = self.sidebar_width() as i32;
        // Browsing leaves space around pictures; black would look like a fault.
        c.fill(0, 0, w, h, if side > 0 { LO } else { FG });
        // Only what the window shows is ever drawn.
        let left = at.x.max(side.into());
        let top = at.y.max(0);
        let right = (at.x + at.w).min(i64::from(w));
        let bottom = (at.y + at.h).min(i64::from(h));
        if right > left && bottom > top {
            let size = (right - left, bottom - top);
            if let Some(layer) = self.gpu_layer(at) {
                c.fill(left as i32, top as i32, size.0 as i32, size.1 as i32, HOLE);
                c.set_layer(layer);
            } else {
                self.render_view(at, (left, top), size);
                if let Some((_, img)) = &self.view.cache {
                    c.image(left as i32, top as i32, img);
                }
            }
        }
        self.draw_selection(c, at);
        self.draw_sidebar(c);
        if let Some(name) = self.loading() {
            let text = format!("Loading {name}...");
            badge(c, &text, self.ui_scale as i32, side);
        } else if let Some(z) = self.view.zoom {
            let text = format!("{:.0}%", z.scale * 100.0);
            badge(c, &text, self.ui_scale as i32, side);
        }
    }

    /// The picture the screen shows: XV's 8-bit mode reduces its colours.
    fn source(&mut self) -> Option<Arc<Image>> {
        let p = self.picture.as_ref()?;
        if !self.mode8 {
            return Some(p.image.clone());
        }
        if self.view.reduced.as_ref().map(|r| r.0) != Some(self.generation) {
            let reduced = Arc::new(ops::quantize_256(&p.image));
            self.view.reduced = Some((self.generation, reduced));
        }
        self.view.reduced.as_ref().map(|r| r.1.clone())
    }

    /// Whether pixels should be shown as blocks at this scale.
    fn blocky(&self, source: &Image, at: Place) -> bool {
        // Far enough in, show the pixels themselves.
        self.display != Display::Smooth || f64::from(source.width()) / (at.w as f64) < 0.26
    }

    /// What to hand the GPU, if it can draw this view. Colour editing and
    /// dithering stay on the CPU.
    fn gpu_layer(&mut self, at: Place) -> Option<Layer> {
        let largest = self.gpu?;
        if self.display == Display::Dithered || self.adjust != Default::default() {
            return None;
        }
        let image = self.source()?;
        (image.width() <= largest && image.height() <= largest).then(|| Layer {
            nearest: self.blocky(&image, at),
            image,
            x: at.x,
            y: at.y,
            w: at.w,
            h: at.h,
        })
    }

    /// Fill the cache with the visible part of the picture.
    fn render_view(&mut self, at: Place, from: (i64, i64), size: (i64, i64)) {
        let key = (self.generation, at, size);
        if self.view.cache.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let Some(source) = self.source() else { return };
        let (iw, ih) = (f64::from(source.width()), f64::from(source.height()));
        let (sx, sy) = (iw / at.w as f64, ih / at.h as f64);
        let region = Region {
            x: (from.0 - at.x) as f64 * sx,
            y: (from.1 - at.y) as f64 * sy,
            w: size.0 as f64 * sx,
            h: size.1 as f64 * sy,
        };
        let filter = if self.blocky(&source, at) {
            Filter::Nearest
        } else {
            Filter::Smooth
        };
        let shown = resample(&source, region, size.0 as u32, size.1 as u32, filter);
        // After scaling, so dragging a slider stays quick on big pictures.
        let shown = ops::adjust(&shown, self.adjust);
        let shown = if self.display == Display::Dithered {
            ops::dither_332(&shown)
        } else {
            shown
        };
        self.view.cache = Some((key, shown));
    }

    fn draw_selection(&self, c: &mut Canvas, at: Place) {
        let (Some(s), Some(p)) = (self.view.selection, &self.picture) else {
            return;
        };
        let (iw, ih) = (i64::from(p.image.width()), i64::from(p.image.height()));
        // Far-off edges are clamped, which keeps the loops short when zoomed.
        let clamp = |v: i64, limit: i32| v.clamp(-4, i64::from(limit) + 4) as i32;
        let sx = |v: u32| clamp(i64::from(v) * at.w / iw + at.x, c.width());
        let sy = |v: u32| clamp(i64::from(v) * at.h / ih + at.y, c.height());
        let (x0, y0) = (sx(s.x), sy(s.y));
        let (x1, y1) = (sx(s.x + s.w) - 1, sy(s.y + s.h) - 1);
        let ink = |i: i32| if i.rem_euclid(12) < 6 { FG } else { WHITE };
        // Two pixels thick, so it shows on a dense display.
        for t in 0..2 {
            for x in x0..=x1 {
                c.point(x, y0 + t, ink(x));
                c.point(x, y1 - t, ink(x));
            }
            for y in y0..=y1 {
                c.point(x0 + t, y, ink(y));
                c.point(x1 - t, y, ink(y));
            }
        }
    }

    /// The image pixel under window position `(x, y)`.
    fn image_point(&self, x: i32, y: i32) -> Option<(u32, u32)> {
        let p = self.picture.as_ref()?;
        let at = self.placement(self.view_size.0, self.view_size.1);
        let map = |v: i32, start: i64, shown: i64, img: u32| {
            let v = (i64::from(v) - start).clamp(0, shown - 1);
            (v * i64::from(img) / shown) as u32
        };
        Some((
            map(x, at.x, at.w, p.image.width()),
            map(y, at.y, at.h, p.image.height()),
        ))
    }

    /// The zoom in effect, whether or not the user has chosen one.
    fn current_zoom(&self) -> Option<Zoom> {
        let p = self.picture.as_ref()?;
        let (w, h) = self.view_size;
        let at = self.placement(w, h);
        let scale = at.w as f64 / f64::from(p.image.width());
        let side = self.sidebar_width();
        let centre = |window: u32, start: i64| (f64::from(window) / 2.0 - start as f64) / scale;
        Some(Zoom {
            scale,
            cx: centre(w.saturating_sub(side), at.x - i64::from(side)),
            cy: centre(h, at.y),
        })
    }

    /// The scale at which the picture just fits, never more than 1.
    fn fit_scale(&self) -> f64 {
        let Some(p) = &self.picture else { return 1.0 };
        let (w, h) = self.view_size;
        let w = w.saturating_sub(self.sidebar_width());
        (f64::from(w) / f64::from(p.image.width()))
            .min(f64::from(h) / f64::from(p.image.height()))
            .min(1.0)
    }

    /// Magnify by `factor`, keeping the picture point under `(x, y)` still.
    pub(crate) fn zoom_about(&mut self, x: i64, y: i64, factor: f64) {
        let Some(old) = self.current_zoom() else {
            return;
        };
        let (w, h) = self.view_size;
        let side = self.sidebar_width();
        let dx = x as f64 - f64::from(w + side) / 2.0;
        let dy = y as f64 - f64::from(h) / 2.0;
        let fit = self.fit_scale();
        let scale = (old.scale * factor).min(MAX_ZOOM);
        if factor < 1.0 && scale <= fit * 1.001 {
            self.view.zoom = None;
            self.fill = false;
            return;
        }
        let keep = |centre: f64, off: f64| centre + off / old.scale - off / scale;
        self.view.zoom = Some(Zoom {
            scale,
            cx: keep(old.cx, dx),
            cy: keep(old.cy, dy),
        });
        self.say(format!("Zoom {:.0}%", scale * 100.0));
    }

    pub(crate) fn zoom_to(&mut self, scale: f64) {
        if let Some(z) = self.current_zoom() {
            self.view.zoom = Some(Zoom { scale, ..z });
            self.say(format!("Zoom {:.0}%", scale * 100.0));
        }
    }

    fn pan(&mut self, dx: i32, dy: i32) {
        // Start from where the picture really is, after edge clamping.
        if self.view.zoom.is_none() {
            return;
        }
        if let Some(z) = self.current_zoom() {
            self.view.zoom = Some(Zoom {
                cx: z.cx - f64::from(dx) / z.scale,
                cy: z.cy - f64::from(dy) / z.scale,
                ..z
            });
        }
    }

    fn view_key(&mut self, key: Key, ctrl: bool, alt: bool) -> bool {
        let step = (self.view_size.0.min(self.view_size.1) / 8) as i32;
        let zoomed = self.view.zoom.is_some();
        match key {
            Key::Left if zoomed => self.pan(step, 0),
            Key::Right if zoomed => self.pan(-step, 0),
            Key::Up if zoomed => self.pan(0, step),
            Key::Down if zoomed => self.pan(0, -step),
            Key::Left => self.run(Cmd::Prev),
            Key::Right => self.run(Cmd::Next),
            // Up and down walk the sidebar's column.
            Key::Up if self.sidebar.open => self.run(Cmd::Prev),
            Key::Down if self.sidebar.open => self.run(Cmd::Next),
            // Escape backs out of one thing at a time.
            Key::Escape if self.view.selection.is_some() => self.view.selection = None,
            Key::Escape if zoomed => self.run(Cmd::Fit),
            Key::Escape if self.fullscreen() => self.run(Cmd::Fullscreen),
            _ => return self.shortcut(key, ctrl, alt),
        }
        true
    }

    pub(crate) fn view_event(&mut self, event: Event) -> bool {
        match event {
            // The compositor decides the final size; the picture follows it.
            Event::Resize { w, h } => {
                self.view_size = (w.clamp(1, 16384), h.clamp(1, 16384));
                true
            }
            // The wheel over the sidebar scrolls it.
            Event::Zoom { x, amount, .. } if x < self.sidebar_width() as i32 => {
                self.scroll_sidebar((-amount / 2).into());
                true
            }
            Event::Pan { dy, .. } if self.view.pointer.0 < self.sidebar_width() as i32 => {
                self.scroll_sidebar((-dy / self.ui_scale.max(1) as i32).into());
                true
            }
            Event::Press {
                button: Button::Left,
                x,
                y,
            } if x < self.sidebar_width() as i32 => {
                if let Some(i) = self.sidebar_hit(y) {
                    self.select(i);
                }
                true
            }
            Event::Zoom { x, y, amount } => {
                let notches = f64::from(amount) / 120.0;
                self.zoom_about(x.into(), y.into(), 1.2f64.powf(notches));
                true
            }
            Event::Pan { dx, dy } => {
                self.pan(dx, dy);
                true
            }
            Event::Press { button, x, y } => match button {
                Button::Left => {
                    // The second click of a pair toggles full screen.
                    if self.view.clicks.double((x / 8 + (y / 8) * 4096) as usize) {
                        self.view.anchor = None;
                        self.run(Cmd::Fullscreen);
                        return true;
                    }
                    self.view.anchor = self.image_point(x, y);
                    self.view.selection = None;
                    true
                }
                Button::Middle => {
                    self.view.drag = Some((x, y, false));
                    true
                }
                Button::Right => {
                    self.run(Cmd::ToggleControls);
                    true
                }
            },
            Event::Move { x, y } => {
                self.view.pointer = (x, y);
                if let Some((lx, ly, moved)) = self.view.drag {
                    let (dx, dy) = (x - lx, y - ly);
                    if moved || dx.abs() > 3 || dy.abs() > 3 {
                        self.pan(dx, dy);
                        self.view.drag = Some((x, y, true));
                        return true;
                    }
                    return false;
                }
                let Some((ax, ay)) = self.view.anchor else {
                    return false;
                };
                if let Some((px, py)) = self.image_point(x, y) {
                    let r = Rect {
                        x: ax.min(px),
                        y: ay.min(py),
                        w: ax.abs_diff(px) + 1,
                        h: ay.abs_diff(py) + 1,
                    };
                    // A plain click (or a one-pixel wobble) selects nothing.
                    self.view.selection = (r.w > 1 && r.h > 1).then_some(r);
                    if let Some(s) = self.view.selection {
                        self.say(format!("Selection: {}x{} at {},{}", s.w, s.h, s.x, s.y));
                    }
                }
                true
            }
            Event::Release {
                button: Button::Left,
                ..
            } => {
                self.view.anchor = None;
                true
            }
            Event::Release {
                button: Button::Middle,
                x,
                y,
            } => {
                // A click without a drag reports the pixel, as XV does.
                if let Some((_, _, false)) = self.view.drag.take() {
                    let at = self.image_point(x, y);
                    if let (Some((px, py)), Some(p)) = (at, &self.picture) {
                        let [r, g, b] = p.image.get(px.into(), py.into());
                        self.say(format!("{px},{py} = {r},{g},{b} (#{r:02x}{g:02x}{b:02x})"));
                    }
                }
                true
            }
            Event::Key { key, ctrl, alt } => self.view_key(key, ctrl, alt),
            _ => false,
        }
    }
}
