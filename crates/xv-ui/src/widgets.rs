//! xv's push buttons, menus, list boxes and scrollbars.

use crate::art;
use crate::canvas::{Area, Canvas, BG, FG, FONT, HI, LO};
use crate::Key;

pub enum Face<'a> {
    Text(&'a str),
    Art(&'a [&'a str]),
}

/// A push button. `lit` is the pressed state.
pub fn button(c: &mut Canvas, a: Area, face: &Face<'_>, lit: bool, active: bool) {
    c.fill(a.x + 1, a.y + 1, a.w - 1, a.h - 1, BG);
    c.bevel(a.x + 1, a.y + 1, a.w - 2, a.h - 2, 2, true);
    c.rect(a.x, a.y, a.w, a.h, FG);
    if lit {
        c.rect(a.x + 1, a.y + 1, a.w - 2, a.h - 2, FG);
    }
    match face {
        Face::Text(s) => c.centred(a.x + a.w / 2, a.y + a.h / 2 + 1, s, FG, !active),
        Face::Art(rows) => {
            let w = rows.first().map_or(0, |r| r.len()) as i32;
            let x = a.x + (1 + a.w - w) / 2;
            let y = a.y + (1 + a.h - rows.len() as i32) / 2;
            c.art(x, y, rows, FG, !active);
        }
    }
}

/// A menu title button, with xv's drop shadow.
pub fn menu_button(c: &mut Canvas, a: Area, title: &str, active: bool) {
    c.fill(a.x + 1, a.y + 1, a.w - 1, a.h - 1, BG);
    c.rect(a.x, a.y, a.w, a.h, FG);
    c.bevel(a.x + 1, a.y + 1, a.w - 2, a.h - 2, 2, true);
    let (x1, y1) = (a.x + a.w, a.y + a.h);
    for i in 1..=2 {
        c.line(a.x + 2, y1 + i, x1 + i, y1 + i, FG);
        c.line(x1 + i, y1 + i, x1 + i, a.y + 2, FG);
    }
    c.centred(a.x + a.w / 2, a.y + a.h / 2 + 1, title, FG, !active);
}

pub fn checkbox(c: &mut Canvas, x: i32, y: i32, label: &str, on: bool) -> Area {
    c.rect(x, y, 12, 12, FG);
    c.bevel(x + 1, y + 1, 10, 10, 2, !on);
    if on {
        c.fill(x + 4, y + 4, 5, 5, FG);
    }
    c.text(x + 19, y + 11, label);
    Area::new(x, y, 19 + FONT.width(label), 13)
}

/// One row of a drop-down menu.
#[derive(Clone, Debug)]
pub struct Item<T> {
    pub label: &'static str,
    pub key: &'static str,
    /// `None` is shown dimmed and cannot be chosen.
    pub value: Option<T>,
    pub checked: bool,
    pub separator: bool,
}

pub fn item<T>(label: &'static str, key: &'static str, value: T) -> Item<T> {
    Item {
        label,
        key,
        value: Some(value),
        checked: false,
        separator: false,
    }
}

pub fn disabled<T>(label: &'static str, key: &'static str) -> Item<T> {
    Item {
        label,
        key,
        value: None,
        checked: false,
        separator: false,
    }
}

pub fn separator<T>() -> Item<T> {
    Item {
        separator: true,
        ..disabled("", "")
    }
}

const SEPARATOR_HIGH: i32 = 5;

fn item_high<T>(i: &Item<T>) -> i32 {
    if i.separator {
        SEPARATOR_HIGH
    } else {
        FONT.line_height() + 1
    }
}

/// Where a menu dropped from `from` goes, kept inside a window of `win_w` x `win_h`.
pub fn menu_area<T>(from: Area, items: &[Item<T>], win_w: i32, win_h: i32) -> Area {
    let widest = items
        .iter()
        .map(|i| FONT.width(i.label) + FONT.width(i.key) + 40)
        .max()
        .unwrap_or(0);
    let w = widest.max(from.w);
    let h = items.iter().map(item_high).sum::<i32>() + 4;
    let x = from.x.min(win_w - w - 4).max(0);
    let y = (from.y + from.h + 1).min(win_h - h - 4).max(0);
    Area::new(x, y, w, h)
}

/// Index of the choosable item at `(x, y)`.
pub fn menu_hit<T>(a: Area, items: &[Item<T>], x: i32, y: i32) -> Option<usize> {
    if !a.contains(x, y) {
        return None;
    }
    let mut top = a.y + 2;
    for (n, i) in items.iter().enumerate() {
        let h = item_high(i);
        if y >= top && y < top + h {
            return i.value.is_some().then_some(n);
        }
        top += h;
    }
    None
}

pub fn menu<T>(c: &mut Canvas, a: Area, items: &[Item<T>], hover: Option<usize>) {
    c.fill(a.x, a.y, a.w, a.h, BG);
    c.rect(a.x - 1, a.y - 1, a.w + 1, a.h + 1, FG);
    c.bevel(a.x, a.y, a.w - 1, a.h - 1, 2, true);
    for i in 1..=2 {
        c.fill(a.x + 2, a.y + a.h + i, a.w, 1, FG);
        c.fill(a.x + a.w + i, a.y + 2, 1, a.h + 1, FG);
    }
    let mut top = a.y + 2;
    for (n, i) in items.iter().enumerate() {
        let h = item_high(i);
        if i.separator {
            c.fill(a.x + 2, top + 1, a.w - 4, 1, LO);
            c.fill(a.x + 2, top + 2, a.w - 4, 1, HI);
        } else {
            if hover == Some(n) {
                c.fill(a.x + 2, top, a.w - 4, h, LO);
            }
            let base = top + FONT.ascent + 2;
            let dim = i.value.is_none();
            if i.checked {
                c.fill(a.x + 6, top + h / 2 - 2, 5, 5, FG);
            }
            c.text_in(&FONT, a.x + 16, base, i.label, FG, dim);
            let kx = a.x + a.w - 8 - FONT.width(i.key);
            c.text_in(&FONT, kx, base, i.key, FG, dim);
        }
        top += h;
    }
}

const BAR: i32 = 19;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Icon {
    #[default]
    None,
    File,
    Dir,
}

/// A scrolling list with its scrollbar.
#[derive(Debug, Default)]
pub struct List {
    pub scroll: usize,
    pub selected: Option<usize>,
    dragging: bool,
}

pub struct Row {
    pub icon: Icon,
    pub text: String,
}

pub enum ListHit {
    None,
    Row(usize),
    Scrolled,
}

impl List {
    pub fn lines(a: Area) -> usize {
        ((a.h - 4) / FONT.line_height()).max(1) as usize
    }

    fn max_scroll(a: Area, len: usize) -> usize {
        len.saturating_sub(Self::lines(a))
    }

    pub fn scroll_by(&mut self, a: Area, len: usize, by: i64) {
        let to = self.scroll as i64 + by;
        self.scroll = to.clamp(0, Self::max_scroll(a, len) as i64) as usize;
    }

    /// Scroll just far enough to show row `n`.
    pub fn reveal(&mut self, a: Area, n: usize) {
        if n < self.scroll {
            self.scroll = n;
        } else if n >= self.scroll + Self::lines(a) {
            self.scroll = n + 1 - Self::lines(a);
        }
    }

    /// Move the selection with a cursor key. Returns true if it was one.
    pub fn key(&mut self, a: Area, len: usize, key: Key) -> bool {
        let page = Self::lines(a) as i64 - 1;
        let by = match key {
            Key::Up => -1,
            Key::Down => 1,
            Key::PageUp => -page,
            Key::PageDown => page,
            Key::Home => -(len as i64),
            Key::End => len as i64,
            _ => return false,
        };
        if len > 0 {
            let from = self.selected.map_or(-1, |s| s as i64);
            let to = (from + by).clamp(0, len as i64 - 1) as usize;
            self.selected = Some(to);
            self.reveal(a, to);
        }
        true
    }

    pub fn press(&mut self, a: Area, len: usize, x: i32, y: i32) -> ListHit {
        if !a.contains(x, y) {
            return ListHit::None;
        }
        if x >= a.x + a.w - BAR {
            let lines = Self::lines(a) as i64;
            if y < a.y + BAR {
                self.scroll_by(a, len, -1);
            } else if y >= a.y + a.h - BAR {
                self.scroll_by(a, len, 1);
            } else if len > Self::lines(a) {
                let thumb = self.thumb_y(a, len);
                if y < thumb {
                    self.scroll_by(a, len, 1 - lines);
                } else if y >= thumb + BAR {
                    self.scroll_by(a, len, lines - 1);
                } else {
                    self.dragging = true;
                }
            }
            return ListHit::Scrolled;
        }
        let row = (y - a.y - 2).max(0) / FONT.line_height();
        let n = self.scroll + row as usize;
        if n < len && (row as usize) < Self::lines(a) {
            ListHit::Row(n)
        } else {
            ListHit::None
        }
    }

    pub fn drag(&mut self, a: Area, len: usize, y: i32) {
        let travel = a.h - 3 * BAR;
        if self.dragging && travel > 0 {
            let at = (y - a.y - BAR - BAR / 2).clamp(0, travel);
            let max = Self::max_scroll(a, len);
            self.scroll = (at as usize * max + travel as usize / 2) / travel as usize;
        }
    }

    pub fn release(&mut self) {
        self.dragging = false;
    }

    fn thumb_y(&self, a: Area, len: usize) -> i32 {
        let max = Self::max_scroll(a, len).max(1);
        a.y + BAR + ((a.h - 3 * BAR) as usize * self.scroll.min(max) / max) as i32
    }

    pub fn draw(&self, c: &mut Canvas, a: Area, rows: impl Fn(usize) -> Row, len: usize) {
        c.fill(a.x, a.y, a.w, a.h, BG);
        c.rect(a.x - 1, a.y - 1, a.w + 1, a.h + 1, FG);
        let line = FONT.line_height();
        let inner = Area::new(a.x + 2, a.y + 2, a.w - BAR - 3, a.h - 4);
        c.clipped(inner, |c| {
            for i in 0..Self::lines(a) {
                let n = self.scroll + i;
                if n >= len {
                    break;
                }
                let top = a.y + 2 + i as i32 * line;
                if self.selected == Some(n) {
                    c.fill(inner.x, top, inner.w, line, LO);
                }
                let row = rows(n);
                let mut x = a.x + 5;
                match row.icon {
                    Icon::None => {}
                    Icon::File => c.art(x, top + 1, art::FILE, FG, false),
                    Icon::Dir => c.art(x, top + 2, art::DIR, FG, false),
                }
                if row.icon != Icon::None {
                    x += 19;
                }
                c.text(x, top + FONT.ascent + 1, &row.text);
            }
        });
        c.bevel(a.x, a.y, a.w - 1, a.h - 1, 2, false);
        self.draw_bar(c, a, len);
    }

    fn draw_bar(&self, c: &mut Canvas, a: Area, len: usize) {
        let x = a.x + a.w - BAR;
        let active = len > Self::lines(a);
        c.fill(x, a.y, BAR, a.h, if active { LO } else { BG });
        c.fill(x - 1, a.y, 1, a.h, FG);
        for (y, rows) in [(a.y, art::UP), (a.y + a.h - BAR, art::DOWN)] {
            c.fill(x, y, BAR, BAR, BG);
            c.art(x + 3, y + 3, rows, FG, false);
            c.bevel(x, y, BAR - 1, BAR - 1, 2, true);
        }
        c.fill(x, a.y + BAR, BAR, 1, FG);
        c.fill(x, a.y + a.h - BAR - 1, BAR, 1, FG);
        if active {
            let t = self.thumb_y(a, len);
            c.fill(x + 1, t + 1, BAR - 2, BAR - 2, BG);
            c.rect(x, t, BAR - 1, BAR - 1, FG);
            for dy in [6, 8, 10, 12] {
                c.fill(x + 6, t + dy, 7, 1, FG);
            }
            c.bevel(x + 1, t + 1, BAR - 3, BAR - 3, 2, true);
        }
    }
}
