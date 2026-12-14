//! The load and save window.

use std::path::{Path, PathBuf};
use std::time::Instant;

use xv_core::SaveFormat;

use crate::app::{file_name, App, Popup, PopupAction};
use crate::canvas::{Area, Canvas, FG, FONT, HI, LO, WHITE};
use crate::widgets::{self, item, Face, Icon, Item, List, ListHit, Row};
use crate::{Button, Event, Key, Window};

pub(crate) struct Entry {
    pub name: String,
    pub is_dir: bool,
}

/// Directory contents: directories first, then files, hidden ones omitted.
pub(crate) fn read_dir(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let mut out: Vec<Entry> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| Entry {
            name: e.file_name().to_string_lossy().into_owned(),
            is_dir: e.path().is_dir(),
        })
        .filter(|e| !e.name.starts_with('.'))
        .collect();
    out.sort_by(|a, b| (!a.is_dir, &a.name).cmp(&(!b.is_dir, &b.name)));
    if dir.parent().is_some() {
        out.insert(
            0,
            Entry {
                name: "..".into(),
                is_dir: true,
            },
        );
    }
    Ok(out)
}

/// Tracks clicks to recognise double clicks.
#[derive(Default)]
pub(crate) struct Clicks(Option<(usize, Instant)>);

impl Clicks {
    pub(crate) fn double(&mut self, row: usize) -> bool {
        let now = Instant::now();
        let double = self
            .0
            .is_some_and(|(r, t)| r == row && now.duration_since(t).as_millis() < 400);
        self.0 = (!double).then_some((row, now));
        double
    }
}

#[derive(Default)]
pub(crate) struct Files {
    pub saving: bool,
    dir: PathBuf,
    entries: Vec<Entry>,
    list: List,
    name: String,
    format: usize,
    greyscale: bool,
    selected_area: bool,
    browse: bool,
    size: (i32, i32),
    clicks: Clicks,
    boxes: Vec<Area>,
    /// The format menu is down; holds the entry under the pointer.
    format_menu: Option<Option<usize>>,
}

struct Layout {
    format: Area,
    colours: Area,
    dir: Area,
    list: Area,
    name: Area,
    buttons: [Area; 4],
}

fn formats() -> Vec<Item<usize>> {
    SaveFormat::ALL
        .iter()
        .enumerate()
        .map(|(n, f)| item(f.label(), "", n))
        .collect()
}

const BUTTONS: [&str; 4] = ["Ok", "Cancel", "Rescan", "Parent"];

impl Layout {
    fn new((w, h): (i32, i32)) -> Self {
        let (w, h) = (w.max(330), h.max(300));
        let line = FONT.line_height();
        let dir_y = 5 + 2 * (line + 6) + 8;
        let list_y = 5 + 3 * (line + 6) + 14;
        let name_y = h - (17 + line);
        let lines = (name_y - 3 * line - list_y - 4) / line;
        Self {
            format: Area::new(w - 180, 5, 160, line + 2),
            colours: Area::new(w - 180, line + 11, 160, line + 2),
            dir: Area::new(10, dir_y, w - 113, line + 2),
            list: Area::new(10, list_y, w - 113, lines.max(1) * line + 4),
            name: Area::new(80, name_y, w - 90, line + 5),
            buttons: std::array::from_fn(|i| Area::new(w - 90, list_y + 4 + i as i32 * 32, 80, 24)),
        }
    }
}

impl App {
    pub(crate) fn open_dialog(&mut self, saving: bool) {
        let current = self.current.and_then(|i| self.files.get(i)).cloned();
        let dir = current
            .as_deref()
            .and_then(Path::parent)
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let dir = dir.canonicalize().unwrap_or(dir);
        self.dialog.saving = saving;
        self.dialog.format_menu = None;
        self.dialog.name = match (saving, current) {
            (true, Some(c)) => {
                let format = SaveFormat::ALL[self.dialog.format];
                file_name(&c.with_extension(format.extension()))
            }
            (true, None) => {
                let format = SaveFormat::ALL[self.dialog.format];
                format!("unnamed.{}", format.extension())
            }
            _ => String::new(),
        };
        self.enter(dir);
        self.show(Window::Files);
    }

    fn enter(&mut self, dir: PathBuf) {
        match read_dir(&dir) {
            Ok(entries) => {
                self.dialog.entries = entries;
                self.dialog.dir = dir;
                self.dialog.list = List::default();
            }
            Err(e) => self.say(format!("Can't read {}: {e}", dir.display())),
        }
    }

    fn parent(&mut self) {
        if let Some(p) = self.dialog.dir.parent() {
            self.enter(p.to_path_buf());
        }
    }

    pub(crate) fn save_to(&mut self, path: &Path) {
        let format = SaveFormat::ALL[self.dialog.format];
        let area = self.view.selection.filter(|_| self.dialog.selected_area);
        let Some(mut img) = self.output_image() else {
            return;
        };
        if let Some(cut) = area.and_then(|r| xv_core::ops::crop(&img, r)) {
            img = cut;
        }
        match xv_core::save(&img, path, format, self.dialog.greyscale) {
            Ok(bytes) => {
                self.say(format!(
                    "Successfully wrote '{}' ({bytes} bytes)",
                    file_name(path)
                ));
                self.hide(Window::Files);
            }
            Err(e) => self.say(format!("Couldn't write '{}': {e}", file_name(path))),
        }
    }

    /// The "Ok" button: act on the file name, or the selected entry.
    fn accept(&mut self) {
        let mut name = self.dialog.name.clone();
        if name.is_empty() {
            let Some(e) = self
                .dialog
                .list
                .selected
                .and_then(|i| self.dialog.entries.get(i))
            else {
                return;
            };
            name.clone_from(&e.name);
        }
        let path = match name.as_str() {
            ".." => return self.parent(),
            n => self.dialog.dir.join(n),
        };
        if path.is_dir() {
            self.dialog.name.clear();
            self.enter(path);
        } else if !self.dialog.saving {
            if self.open_path(&path) && !self.dialog.browse {
                self.hide(Window::Files);
            }
        } else if path.exists() {
            self.popup = Some(Popup {
                window: Window::Files,
                lines: vec![format!("Overwrite existing file '{}'?", file_name(&path))],
                buttons: vec![("Ok", Some(PopupAction::Overwrite(path))), ("Cancel", None)],
            });
        } else {
            self.save_to(&path);
        }
    }

    fn click_row(&mut self, n: usize) {
        self.dialog.list.selected = Some(n);
        let double = self.dialog.clicks.double(n);
        let Some(e) = self.dialog.entries.get(n) else {
            return;
        };
        if e.is_dir {
            if double {
                if e.name == ".." {
                    self.parent();
                } else {
                    let to = self.dialog.dir.join(&e.name);
                    self.enter(to);
                }
            }
        } else {
            self.dialog.name.clone_from(&e.name);
            if double {
                self.accept();
            }
        }
    }

    fn choose_format(&mut self, n: usize) {
        self.dialog.format = n;
        let format = SaveFormat::ALL[n];
        if !self.dialog.name.is_empty() {
            let renamed = Path::new(&self.dialog.name).with_extension(format.extension());
            self.dialog.name = renamed.to_string_lossy().into_owned();
        }
    }

    pub(crate) fn draw_files(&mut self, c: &mut Canvas) {
        self.dialog.size = (c.width(), c.height());
        let l = Layout::new(self.dialog.size);
        let d = &mut self.dialog;
        let title = if d.saving { "Save" } else { "Load" };
        c.centred(50, 26, title, FG, false);
        c.rect(20, 12, 60, 28, FG);
        c.bevel(21, 13, 58, 26, 2, true);

        for (area, label, value) in [
            (l.format, "Format:", SaveFormat::ALL[d.format].label()),
            (
                l.colours,
                "Colors:",
                if d.greyscale {
                    "Greyscale"
                } else {
                    "Full Color"
                },
            ),
        ] {
            c.text_in(
                &FONT,
                area.x - 6 - FONT.width("Format:"),
                area.y + FONT.ascent + 1,
                label,
                FG,
                !d.saving,
            );
            widgets::menu_button(c, area, value, d.saving);
        }

        widgets::menu_button(c, l.dir, &tail(&d.dir.to_string_lossy(), l.dir.w - 8), true);

        let entries = &d.entries;
        d.list.draw(
            c,
            l.list,
            |i| Row {
                icon: if entries[i].is_dir {
                    Icon::Dir
                } else {
                    Icon::File
                },
                text: entries[i].name.clone(),
            },
            entries.len(),
        );
        let under = l.list.y + l.list.h + 8 + FONT.ascent;
        let plural = if entries.len() == 1 { "" } else { "s" };
        c.text(10, under, &format!("{} file{plural}", entries.len()));

        d.boxes.clear();
        let cx = 110;
        let cy = under - 11;
        if d.saving {
            d.boxes.push(widgets::checkbox(
                c,
                cx,
                cy,
                "Selected Area",
                d.selected_area,
            ));
        } else {
            d.boxes
                .push(widgets::checkbox(c, cx, cy, "Browse", d.browse));
        }

        for (area, label) in l.buttons.iter().zip(BUTTONS) {
            widgets::button(c, *area, &Face::Text(label), false, true);
        }

        let n = l.name;
        let base = n.y + 3 + FONT.ascent;
        c.text(10, base, if d.saving { "Save file:" } else { "Load file:" });
        c.fill(n.x, n.y, n.w, n.h, WHITE);
        c.rect(n.x - 1, n.y - 1, n.w + 1, n.h + 1, FG);
        c.fill(n.x, n.y + n.h + 1, n.w, 1, LO);
        c.fill(n.x, n.y + n.h + 2, n.w, 1, HI);
        let shown = tail(&d.name, n.w - 10);
        c.text(n.x + 3, base, &shown);
        c.fill(n.x + 4 + FONT.width(&shown), n.y + 3, 1, n.h - 6, FG);

        if let Some(hover) = d.format_menu {
            let items = formats();
            let area = widgets::menu_area(l.format, &items, c.width(), c.height());
            widgets::menu(c, area, &items, hover);
        }
    }

    pub(crate) fn files_event(&mut self, event: Event) -> bool {
        if let Event::Resize { w, h } = event {
            self.dialog.size = (w as i32, h as i32);
            return true;
        }
        let l = Layout::new(self.dialog.size);
        let len = self.dialog.entries.len();
        if self.dialog.format_menu.is_some() {
            let items = formats();
            let (w, h) = self.dialog.size;
            let area = widgets::menu_area(l.format, &items, w, h);
            match event {
                Event::Move { x, y } => {
                    self.dialog.format_menu = Some(widgets::menu_hit(area, &items, x, y));
                }
                Event::Press { x, y, .. } => {
                    self.dialog.format_menu = None;
                    if let Some(n) = widgets::menu_hit(area, &items, x, y) {
                        self.choose_format(n);
                    }
                }
                Event::Key {
                    key: Key::Escape, ..
                } => self.dialog.format_menu = None,
                _ => {}
            }
            return true;
        }
        match event {
            Event::Press {
                button: Button::Left,
                x,
                y,
            } => {
                match self.dialog.list.press(l.list, len, x, y) {
                    ListHit::Row(n) => {
                        self.click_row(n);
                        return true;
                    }
                    ListHit::Scrolled => return true,
                    ListHit::None => {}
                }
                if self.dialog.saving && l.format.contains(x, y) {
                    self.dialog.format_menu = Some(None);
                } else if self.dialog.saving && l.colours.contains(x, y) {
                    self.dialog.greyscale = !self.dialog.greyscale;
                } else if l.dir.contains(x, y) {
                    self.parent();
                } else if self.dialog.boxes.first().is_some_and(|b| b.contains(x, y)) {
                    if self.dialog.saving {
                        self.dialog.selected_area = !self.dialog.selected_area;
                    } else {
                        self.dialog.browse = !self.dialog.browse;
                    }
                } else {
                    match l.buttons.iter().position(|b| b.contains(x, y)) {
                        Some(0) => self.accept(),
                        Some(1) => self.hide(Window::Files),
                        Some(2) => self.enter(self.dialog.dir.clone()),
                        Some(3) => self.parent(),
                        _ => return false,
                    }
                }
                true
            }
            Event::Move { y, .. } => {
                self.dialog.list.drag(l.list, len, y);
                true
            }
            Event::Release { .. } => {
                self.dialog.list.release();
                true
            }
            Event::Wheel { lines, .. } => {
                self.dialog.list.scroll_by(l.list, len, i64::from(lines));
                true
            }
            Event::Key { key, ctrl, alt } => {
                if self.dialog.list.key(l.list, len, key) {
                    let chosen = self.dialog.list.selected;
                    if let Some(e) = chosen.and_then(|i| self.dialog.entries.get(i)) {
                        self.dialog.name.clone_from(&e.name);
                    }
                    return true;
                }
                match key {
                    Key::Enter => self.accept(),
                    Key::Escape => self.hide(Window::Files),
                    Key::Backspace => {
                        self.dialog.name.pop();
                    }
                    Key::Char('u') if ctrl => self.dialog.name.clear(),
                    Key::Char(ch) if !ctrl && !alt && !ch.is_control() => {
                        if self.dialog.name.len() < 255 {
                            self.dialog.name.push(ch);
                        }
                    }
                    _ => return false,
                }
                true
            }
            _ => false,
        }
    }
}

/// The end of `s` that fits in `width` pixels.
pub(crate) fn tail(s: &str, width: i32) -> String {
    let mut start = 0;
    let mut used = FONT.width(s);
    for (i, ch) in s.char_indices() {
        if used <= width {
            break;
        }
        used -= FONT.width(ch.encode_utf8(&mut [0; 4]));
        start = i + ch.len_utf8();
    }
    s[start..].to_owned()
}
