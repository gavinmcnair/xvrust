//! A column of thumbnails down the left of the image window, for skimming a
//! folder. The window keeps its size while it is open.

use std::path::PathBuf;

use crate::app::{file_name, App};
use crate::canvas::{Canvas, BG, FG, FONT, HI, LO};

/// Width and row height, in interface pixels.
const WIDTH: i32 = 112;
const CELL: i32 = 86;
const BAR: i32 = 8;

#[derive(Default)]
pub(crate) struct Sidebar {
    pub open: bool,
    /// Scroll position, in interface pixels.
    scroll: i64,
    /// The file last scrolled into view, so wheel scrolling is not undone.
    followed: Option<usize>,
}

impl App {
    /// Device pixels the sidebar takes from the image window.
    pub(crate) fn sidebar_width(&self) -> u32 {
        if self.sidebar.open && self.picture.is_some() {
            (WIDTH * self.ui_scale as i32) as u32
        } else {
            0
        }
    }

    fn sidebar_rows_height(&self) -> i64 {
        self.files.len() as i64 * i64::from(CELL)
    }

    fn scroll_limit(&self, height: i64) -> i64 {
        (self.sidebar_rows_height() - height).max(0)
    }

    pub(crate) fn draw_sidebar(&mut self, c: &mut Canvas) {
        let width = self.sidebar_width();
        if width == 0 {
            return;
        }
        let k = self.ui_scale.max(1) as i32;
        let height = c.height() / k + 1;
        // Bring the current file into view when it changes.
        if self.sidebar.followed != self.current {
            self.sidebar.followed = self.current;
            if let Some(i) = self.current {
                let top = i as i64 * i64::from(CELL);
                let spare = i64::from(height - CELL).max(0);
                if top < self.sidebar.scroll || top > self.sidebar.scroll + spare {
                    self.sidebar.scroll = top - spare / 2;
                }
            }
        }
        let limit = self.scroll_limit(height.into());
        self.sidebar.scroll = self.sidebar.scroll.clamp(0, limit);
        let scroll = self.sidebar.scroll;

        let mut s = Canvas::new(WIDTH as u32, height as u32);
        let first = (scroll / i64::from(CELL)) as usize;
        let shown = (height / CELL + 2) as usize;
        let mut wanted: Vec<PathBuf> = Vec::new();
        let mut thumbs = Vec::new();
        for (i, path) in self.files.iter().enumerate().skip(first).take(shown) {
            let y = (i as i64 * i64::from(CELL) - scroll) as i32;
            if self.current == Some(i) {
                s.fill(2, y + 2, WIDTH - BAR - 6, CELL - 4, LO);
                s.bevel(2, y + 2, WIDTH - BAR - 7, CELL - 5, 2, false);
            }
            let centre = ((WIDTH - BAR) / 2, y + 34);
            match self.thumbs.get(path) {
                Some(Some(t)) => thumbs.push((centre, t)),
                other => {
                    s.rect(centre.0 - 24, centre.1 - 20, 48, 40, FG);
                    s.bevel(centre.0 - 23, centre.1 - 19, 46, 38, 2, true);
                    if other.is_some() {
                        s.centred(centre.0, centre.1, "?", FG, false);
                    }
                }
            }
            let name = fit(&file_name(path), WIDTH - BAR - 10);
            s.text(
                centre.0 - FONT.width(&name) / 2,
                y + 68 + FONT.ascent,
                &name,
            );
        }
        // What is on screen first, then what scrolling would reveal.
        let ahead = first..(first + 4 * shown).min(self.files.len());
        let behind = first.saturating_sub(shown)..first;
        wanted.extend(ahead.chain(behind).map(|i| self.files[i].clone()));
        self.thumbs.want(wanted);

        // A plain scroll indicator and the edge of the column.
        s.fill(WIDTH - BAR - 1, 0, 1, height, FG);
        s.fill(WIDTH - BAR, 0, BAR - 1, height, LO);
        let total = self.sidebar_rows_height();
        if limit > 0 {
            let view = i64::from(c.height() / k);
            let size = (view * view / total).max(20);
            let at = scroll * (view - size) / limit;
            s.fill(WIDTH - BAR, at as i32, BAR - 1, size as i32, BG);
            s.bevel(WIDTH - BAR, at as i32, BAR - 2, size as i32 - 1, 1, true);
        }
        s.fill(WIDTH - 1, 0, 1, height, HI);

        c.enlarged(&s, k);
        let cell = (WIDTH - BAR - 12, 62);
        for ((x, y), t) in thumbs {
            c.sharp((x * k, y * k), (cell.0 * k, cell.1 * k), t);
        }
    }

    /// The file under `y`, in device pixels.
    pub(crate) fn sidebar_hit(&self, y: i32) -> Option<usize> {
        let at = i64::from(y / self.ui_scale.max(1) as i32) + self.sidebar.scroll;
        let i = usize::try_from(at / i64::from(CELL)).ok()?;
        (i < self.files.len()).then_some(i)
    }

    /// Scroll by interface pixels.
    pub(crate) fn scroll_sidebar(&mut self, by: i64) {
        let height = i64::from(self.view_size.1 / self.ui_scale.max(1));
        let limit = self.scroll_limit(height);
        self.sidebar.scroll = (self.sidebar.scroll + by).clamp(0, limit);
    }

    /// Show or hide the sidebar.
    pub(crate) fn toggle_sidebar(&mut self) {
        if self.picture.is_none() {
            self.say("Load an image first.");
            return;
        }
        self.sidebar.open = !self.sidebar.open;
        self.sidebar.followed = None;
        self.view.zoom = None;
        if self.sidebar.open {
            // A window hugging a small picture is no use for browsing.
            let (sw, sh) = self.screen;
            let w = (self.view_size.0 + self.sidebar_width()).max(sw * 3 / 5);
            let h = self.view_size.1.max(sh * 3 / 5);
            if !self.keep_size && !self.fullscreen() {
                self.set_view_size(w.into(), h.into());
                self.fill = false;
            }
        } else {
            self.fit_window_to_picture();
        }
    }
}

/// `name` shortened from the middle to fit `width`, keeping the extension.
fn fit(name: &str, width: i32) -> String {
    if FONT.width(name) <= width {
        return name.to_owned();
    }
    let chars: Vec<char> = name.chars().collect();
    let tail: String = chars[chars.len().saturating_sub(6)..].iter().collect();
    let mut head = String::new();
    for &c in &chars {
        head.push(c);
        if FONT.width(&format!("{head}..{tail}")) > width {
            head.pop();
            break;
        }
    }
    format!("{head}..{tail}")
}
