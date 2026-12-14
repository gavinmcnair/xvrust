//! The "xv info" window.

use crate::app::{file_name, App};
use crate::canvas::{Canvas, FG, FONT, HI, LO};
use crate::original_art;
use crate::{Event, Key, Window};

impl App {
    pub(crate) fn draw_info(&mut self, c: &mut Canvas) {
        let w = c.width();
        let line = FONT.line_height();
        c.art(14, 22, original_art::XV_LOGO, FG, false);
        c.art(w - 86, 22, original_art::XV_LOGO, FG, false);
        let title = concat!("XV   -   xvrust ", env!("CARGO_PKG_VERSION"));
        c.centred(w / 2, 36 - line, title, FG, false);
        c.centred(w / 2, 36, "A Rust rewrite in the spirit of XV", FG, false);
        c.centred(w / 2, 36 + line, "Original XV by John Bradley", FG, false);

        let mut rows: Vec<(&str, String)> = Vec::new();
        let shown = self.placement(self.view_size.0, self.view_size.1);
        if let Some(p) = &self.picture {
            let m = &p.meta;
            let (iw, ih) = (p.image.width(), p.image.height());
            let pct = |v: u32, of: u32| f64::from(v) * 100.0 / f64::from(of);
            let name = self.current.map(|i| file_name(&self.files[i]));
            rows.push(("Filename:", name.unwrap_or_else(|| "(not saved)".into())));
            let colour = if m.greyscale { "greyscale" } else { "colour" };
            rows.push((
                "Format:",
                format!("{}, {colour} ({} bytes)", m.format, m.file_size),
            ));
            rows.push(("Resolution:", format!("{} x {}", m.width, m.height)));
            rows.push((
                "Cropping:",
                if (iw, ih) == (m.width, m.height) {
                    "none".into()
                } else {
                    format!("{iw} x {ih}")
                },
            ));
            rows.push((
                "Expansion:",
                format!(
                    "{:.2}% x {:.2}%  ({} x {})",
                    pct(shown.w as u32, iw),
                    pct(shown.h as u32, ih),
                    shown.w,
                    shown.h
                ),
            ));
            if m.pages > 1 {
                rows.push(("Page:", format!("{} of {}", m.page + 1, m.pages)));
            }
            rows.push((
                "Selection:",
                self.view.selection.map_or_else(
                    || "none".into(),
                    |s| format!("{} x {} at {},{}", s.w, s.h, s.x, s.y),
                ),
            ));
            rows.push((
                "Colors:",
                if self.mode8 {
                    "8-bit mode".into()
                } else {
                    "24-bit mode".into()
                },
            ));
            for (label, value) in &m.details {
                rows.push((label, value.clone()));
            }
        }
        rows.push(("Drawn by:", self.renderer.clone()));

        let h = c.height();
        for y in [72, h - 42, h - 22] {
            c.fill(0, y, w, 1, FG);
            c.fill(0, y + 1, w, 1, LO);
            c.fill(0, y + 2, w, 1, HI);
        }
        for (n, (label, value)) in rows.iter().enumerate() {
            let y = 80 + n as i32 * (line + 3) + FONT.ascent;
            c.text(108 - FONT.width(label), y, label);
            c.text(118, y, value);
        }
        c.text(10, h - 37 + FONT.ascent, &self.status[0]);
        c.text(10, h - 17 + FONT.ascent, &self.status[1]);
    }

    pub(crate) fn info_event(&mut self, event: Event) -> bool {
        match event {
            Event::Key {
                key: Key::Escape | Key::Char('i' | 'q'),
                ..
            } => {
                self.hide(Window::Info);
                true
            }
            Event::Resize { .. } => true,
            _ => false,
        }
    }
}
