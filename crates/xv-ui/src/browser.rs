//! The visual schnauzer: a grid of thumbnails for one directory.

use std::path::{Path, PathBuf};

use crate::app::{file_name, App};
use crate::art;
use crate::canvas::{Area, Canvas, BG, FG, FONT, HI, LO};
use crate::files::{read_dir, Clicks, Entry};
use crate::widgets::{self, Face};
use crate::{Button, Event, Key, Window};

const CELL_W: i32 = 100;
const CELL_H: i32 = 88;
const BAR: i32 = 34;

#[derive(Default)]
pub(crate) struct Browser {
    dir: PathBuf,
    entries: Vec<Entry>,
    selected: Option<usize>,
    scroll: usize,
    size: (i32, i32),
    clicks: Clicks,
}

impl Browser {
    fn columns(&self) -> usize {
        ((self.size.0.max(340) - 4) / CELL_W).max(1) as usize
    }

    fn rows_shown(&self) -> usize {
        ((self.size.1.max(240) - BAR) / CELL_H).max(1) as usize
    }

    fn scroll_by(&mut self, rows: i64) {
        let total = self.entries.len().div_ceil(self.columns());
        let max = total.saturating_sub(self.rows_shown()) as i64;
        self.scroll = (self.scroll as i64 + rows).clamp(0, max) as usize;
    }

    fn buttons(&self) -> [Area; 3] {
        let y = self.size.1.max(240) - BAR + 5;
        std::array::from_fn(|i| Area::new(8 + 88 * i as i32, y, 80, 24))
    }

    /// The files on screen, then those just below and above.
    fn wanted(&self) -> Vec<PathBuf> {
        let cols = self.columns();
        let page = (self.rows_shown() + 1) * cols;
        let first = self.scroll * cols;
        let after = first..(first + 3 * page).min(self.entries.len());
        let before = first.saturating_sub(page)..first.min(self.entries.len());
        after
            .chain(before)
            .filter_map(|n| self.entries.get(n))
            .filter(|e| !e.is_dir)
            .map(|e| self.dir.join(&e.name))
            .collect()
    }

    fn enter(&mut self, dir: PathBuf) -> std::io::Result<()> {
        self.entries = read_dir(&dir)?;
        self.entries.sort_by(|a, b| {
            let parent = |e: &Entry| e.name != "..";
            (parent(a), !a.is_dir)
                .cmp(&(parent(b), !b.is_dir))
                .then_with(|| xv_core::natural_order(&a.name, &b.name))
        });
        self.dir = dir;
        self.selected = None;
        self.scroll = 0;
        Ok(())
    }
}

impl App {
    pub(crate) fn open_browser(&mut self) {
        let dir = self
            .current
            .and_then(|i| self.files.get(i))
            .and_then(|f| f.parent())
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        self.browse(dir.canonicalize().unwrap_or(dir));
        self.show(Window::Browser);
    }

    /// Ask for the thumbnails now in view.
    fn want_thumbnails(&mut self) {
        let wanted = self.browser.wanted();
        self.thumbs.want(wanted);
    }

    fn browse(&mut self, dir: PathBuf) {
        if let Err(e) = self.browser.enter(dir.clone()) {
            self.say(format!("Can't read {}: {e}", dir.display()));
        }
        self.want_thumbnails();
    }

    fn activate(&mut self, n: usize) {
        let Some(e) = self.browser.entries.get(n) else {
            return;
        };
        if e.name == ".." {
            if let Some(p) = self.browser.dir.parent() {
                self.browse(p.to_path_buf());
            }
        } else if e.is_dir {
            self.browse(self.browser.dir.join(&e.name));
        } else {
            let path = self.browser.dir.join(&e.name);
            self.open_path(&path);
        }
    }

    pub(crate) fn draw_browser(&mut self, c: &mut Canvas) {
        self.browser.size = (c.width(), c.height());
        self.want_thumbnails();
        let b = &self.browser;
        let thumbs = &self.thumbs;
        let cols = b.columns();
        let bottom = c.height() - BAR;
        c.clipped(Area::new(0, 0, c.width(), bottom), |c| {
            let first = b.scroll * cols;
            let shown = (b.rows_shown() + 1) * cols;
            for (n, e) in b.entries.iter().enumerate().skip(first).take(shown) {
                let slot = n - first;
                let x = 4 + (slot % cols) as i32 * CELL_W;
                let y = 4 + (slot / cols) as i32 * CELL_H;
                let selected = b.selected == Some(n);
                if selected {
                    c.fill(x, y, CELL_W - 4, CELL_H - 4, LO);
                }
                let (cx, cy) = (x + 48, y + 32);
                let thumb = (!e.is_dir).then(|| thumbs.get(&b.dir.join(&e.name)));
                match thumb.flatten() {
                    Some(Some(t)) => c.sharp((cx, cy), (CELL_W - 10, 62), t),
                    other => {
                        c.rect(cx - 24, cy - 20, 48, 40, FG);
                        c.bevel(cx - 23, cy - 19, 46, 38, 2, true);
                        if e.is_dir {
                            c.art(cx - 6, cy - 5, art::DIR, FG, false);
                        } else if other.is_some() {
                            c.centred(cx, cy, "?", FG, false);
                        } else {
                            c.art(cx - 5, cy - 6, art::FILE, FG, false);
                        }
                    }
                }
                c.clipped(Area::new(x + 2, y, CELL_W - 8, CELL_H), |c| {
                    let w = FONT.width(&e.name).min(CELL_W - 8);
                    c.text(cx - w / 2, y + 66 + FONT.ascent, &e.name);
                });
            }
        });
        c.fill(0, bottom, c.width(), BAR, BG);
        for (i, ink) in [FG, LO, HI].into_iter().enumerate() {
            c.fill(0, bottom - 2 + i as i32, c.width(), 1, ink);
        }
        for (area, label) in b.buttons().iter().zip(["Parent", "Rescan", "Close"]) {
            widgets::button(c, *area, &Face::Text(label), false, true);
        }
        let mut what = b.dir.display().to_string();
        if let Some(e) = b.selected.and_then(|n| b.entries.get(n)) {
            what = file_name(&b.dir.join(&e.name));
        }
        c.text(280, bottom + 8 + FONT.ascent, &what);
    }

    pub(crate) fn browser_event(&mut self, event: Event) -> bool {
        match event {
            Event::Resize { w, h } => {
                self.browser.size = (w as i32, h as i32);
                self.browser.scroll_by(0);
            }
            Event::Press {
                button: Button::Left,
                x,
                y,
            } => {
                if let Some(i) = self.browser.buttons().iter().position(|b| b.contains(x, y)) {
                    match i {
                        0 => {
                            if let Some(p) = self.browser.dir.parent() {
                                self.browse(p.to_path_buf());
                            }
                        }
                        1 => {
                            let shown = self.browser.wanted();
                            self.thumbs.forget(&shown);
                            self.browse(self.browser.dir.clone());
                        }
                        _ => self.hide(Window::Browser),
                    }
                    return true;
                }
                let b = &mut self.browser;
                let col = ((x - 4) / CELL_W).max(0) as usize;
                let row = ((y - 4) / CELL_H).max(0) as usize;
                let n = (b.scroll + row) * b.columns() + col;
                if y >= b.size.1 - BAR || col >= b.columns() || n >= b.entries.len() {
                    b.selected = None;
                } else {
                    b.selected = Some(n);
                    if b.clicks.double(n) {
                        self.activate(n);
                    }
                }
            }
            Event::Wheel { lines, .. } => self.browser.scroll_by(i64::from(lines.signum())),
            Event::Key { key, .. } => {
                let b = &mut self.browser;
                let cols = b.columns() as i64;
                let by = match key {
                    Key::Left => -1,
                    Key::Right => 1,
                    Key::Up => -cols,
                    Key::Down => cols,
                    Key::Enter => {
                        if let Some(n) = b.selected {
                            self.activate(n);
                        }
                        return true;
                    }
                    Key::PageUp => {
                        b.scroll_by(-(b.rows_shown() as i64));
                        return true;
                    }
                    Key::PageDown => {
                        b.scroll_by(b.rows_shown() as i64);
                        return true;
                    }
                    Key::Escape | Key::Char('q') => {
                        self.hide(Window::Browser);
                        return true;
                    }
                    _ => return false,
                };
                if b.entries.is_empty() {
                    return false;
                }
                let from = b.selected.map_or(-1, |s| s as i64);
                let to = (from + by).clamp(0, b.entries.len() as i64 - 1) as usize;
                b.selected = Some(to);
                let row = to / b.columns();
                if row < b.scroll {
                    b.scroll = row;
                } else if row >= b.scroll + b.rows_shown() {
                    b.scroll = row + 1 - b.rows_shown();
                }
            }
            _ => return false,
        }
        true
    }
}
