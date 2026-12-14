//! The image window.

use std::sync::LazyLock;

use xv_core::{ops, Image, Rect};

use crate::app::{App, Cmd, Display};
use crate::canvas::{Area, Canvas, FG, MONO, WHITE};
use crate::original_art;
use crate::{Button, Event};

#[derive(Default)]
pub(crate) struct View {
    /// Selected rectangle, in image coordinates.
    pub selection: Option<Rect>,
    anchor: Option<(u32, u32)>,
    cache: Option<((u64, u32, u32), Image)>,
    /// Where the current popup's buttons were last drawn.
    pub popup_buttons: Vec<Area>,
}

/// XV's own start-up picture (see `assets/xv-original/LICENSE`).
static STARTUP: LazyLock<Option<Image>> = LazyLock::new(|| {
    xv_core::load_bytes(include_bytes!("../assets/xv-original/startup.ppm"), "")
        .ok()
        .map(|l| l.image)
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

impl App {
    pub(crate) fn draw_view(&mut self, c: &mut Canvas) {
        let (w, h) = (c.width() as u32, c.height() as u32);
        let Some(p) = &self.picture else {
            draw_startup(c);
            return;
        };
        let at = self.placement(w, h);
        let adjust = self.adjust;
        let key = (self.generation, at.w, at.h);
        if self.view.cache.as_ref().is_none_or(|(k, _)| *k != key) {
            let source = if self.mode8 {
                ops::quantize_256(&p.image)
            } else {
                p.image.clone()
            };
            let shown = if (at.w, at.h) == (source.width(), source.height()) {
                source
            } else if self.display == Display::Smooth {
                ops::scale_smooth(&source, at.w, at.h)
            } else {
                ops::scale_nearest(&source, at.w, at.h)
            };
            // After scaling, so dragging a slider stays quick on big pictures.
            let shown = ops::adjust(&shown, adjust);
            let shown = if self.display == Display::Dithered {
                ops::dither_332(&shown)
            } else {
                shown
            };
            self.view.cache = Some((key, shown));
        }
        c.fill(0, 0, c.width(), c.height(), FG);
        if let Some((_, img)) = &self.view.cache {
            c.image(at.x as i32, at.y as i32, img);
        }
        if let Some(s) = self.view.selection {
            let (iw, ih) = (u64::from(p.image.width()), u64::from(p.image.height()));
            let sx = |v: u32| (u64::from(v) * u64::from(at.w) / iw) as i32 + at.x as i32;
            let sy = |v: u32| (u64::from(v) * u64::from(at.h) / ih) as i32 + at.y as i32;
            let (x0, y0) = (sx(s.x), sy(s.y));
            let (x1, y1) = (sx(s.x + s.w) - 1, sy(s.y + s.h) - 1);
            let ink = |i: i32| if (i / 6) % 2 == 0 { FG } else { WHITE };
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
    }

    /// The image pixel under window position `(x, y)`.
    fn image_point(&self, x: i32, y: i32) -> Option<(u32, u32)> {
        let p = self.picture.as_ref()?;
        let at = self.placement(self.view_size.0, self.view_size.1);
        let map = |v: i32, start: u32, view: u32, img: u32| {
            let v = (v - start as i32).clamp(0, view as i32 - 1) as u64;
            (v * u64::from(img) / u64::from(view)) as u32
        };
        Some((
            map(x, at.x, at.w, p.image.width()),
            map(y, at.y, at.h, p.image.height()),
        ))
    }

    pub(crate) fn view_event(&mut self, event: Event) -> bool {
        match event {
            // The compositor decides the final size; the picture follows it.
            Event::Resize { w, h } => {
                self.view_size = (w.clamp(1, 16384), h.clamp(1, 16384));
                true
            }
            Event::Press { button, x, y } => match button {
                Button::Left => {
                    self.view.anchor = self.image_point(x, y);
                    self.view.selection = None;
                    true
                }
                Button::Middle => {
                    let at = self.image_point(x, y);
                    if let (Some((px, py)), Some(p)) = (at, &self.picture) {
                        let [r, g, b] = p.image.get(px.into(), py.into());
                        self.say(format!("{px},{py} = {r},{g},{b} (#{r:02x}{g:02x}{b:02x})"));
                    }
                    true
                }
                Button::Right => {
                    self.run(Cmd::ToggleControls);
                    true
                }
            },
            Event::Move { x, y } => {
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
            Event::Key { key, ctrl, alt } => self.shortcut(key, ctrl, alt),
            _ => false,
        }
    }
}
