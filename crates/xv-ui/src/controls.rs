//! The "xv controls" window, laid out as the original lays it out.

use xv_core::ops::Algorithm as A;

use crate::app::{file_name, App, Cmd, Display};
use crate::art;
use crate::canvas::{Area, Canvas, BG, FG, FONT, HI, LO};
use crate::original_art;
use crate::widgets::{self, disabled, item, separator, Face, Icon, Item, List, ListHit, Row};
use crate::{Button, Event, Key, Window};

#[derive(Default)]
pub(crate) struct Controls {
    list: List,
    size: (i32, i32),
    menu: Option<Menu>,
    pressed: Option<usize>,
    pointer: (i32, i32),
}

struct Menu {
    which: usize,
    hover: Option<usize>,
}

impl Controls {
    pub(crate) fn reveal(&mut self, i: usize) {
        self.list.selected = Some(i);
        let l = Layout::new(self.size);
        self.list.reveal(l.list, i);
    }
}

const MENUS: [&str; 7] = [
    "Display",
    "24/8 Bit",
    "Algorithms",
    "FLmask",
    "Root",
    "Windows",
    "Image Size",
];

#[derive(Clone, Copy)]
enum Look {
    Text(&'static str),
    Art(&'static [&'static str]),
}

struct Push {
    area: Area,
    look: Look,
    /// `None` is a button whose feature does not exist yet; it is drawn dimmed.
    cmd: Option<Cmd>,
}

struct Layout {
    w: i32,
    list: Area,
    count: Area,
    logo: Area,
    menus: [Area; 7],
    buttons: Vec<Push>,
    frame: Area,
    /// Top of the bottom button block.
    top: i32,
}

impl Layout {
    fn new((w, h): (i32, i32)) -> Self {
        let (w, h) = (w.max(440), h.max(332));
        let chigh = FONT.height();
        let lines = ((h - 172) / FONT.line_height()).max(1);
        let list = Area::new(6, 53, w - 71 - 18, FONT.line_height() * lines + 4);

        let mut buttons = Vec::new();
        let mut push = |x, y, w, h, look, cmd| {
            buttons.push(Push {
                area: Area::new(x, y, w, h),
                look,
                cmd,
            })
        };

        // Right-hand column.
        let mut top_skip = list.y - 1;
        let mut skip = f64::from(list.h - (chigh + 5)) / 6.0;
        if skip > 29.0 {
            skip = 28.0;
            top_skip += ((f64::from(list.h) - (6.0 * skip + f64::from(chigh + 5))) / 2.0) as i32;
        }
        let column = [
            ("Next", Some(Cmd::Next)),
            ("Prev", Some(Cmd::Prev)),
            ("Load", Some(Cmd::Load)),
            ("Save", Some(Cmd::Save)),
            ("Print", Some(Cmd::AskPrint)),
            ("Delete", Some(Cmd::Delete)),
        ];
        let rx = w - 71 - 6;
        for (i, (name, cmd)) in column.into_iter().enumerate() {
            let y = top_skip + (i as f64 * skip) as i32;
            push(rx, y, 71, 21, Look::Text(name), cmd);
        }

        // Two bottom rows.
        let left = (w - 36 * 12) / 2;
        let top = h + 5 - (2 * 25 + 5 + 4);
        let row0: [(&[&str], Option<Cmd>); 10] = [
            (art::COPY, Some(Cmd::Copy)),
            (art::CUT, Some(Cmd::Cut)),
            (art::PASTE, Some(Cmd::Paste)),
            (art::CLEAR, Some(Cmd::Clear)),
            (art::SMALLER, Some(Cmd::Shrink)),
            (art::BIGGER, Some(Cmd::Grow)),
            (art::ROTL, Some(Cmd::RotateCcw)),
            (art::ROTR, Some(Cmd::RotateCw)),
            (art::FLIPH, Some(Cmd::FlipH)),
            (art::FLIPV, Some(Cmd::FlipV)),
        ];
        for (i, (icon, cmd)) in row0.into_iter().enumerate() {
            push(left + 36 * i as i32, top, 35, 24, Look::Art(icon), cmd);
        }
        push(left + 360, top, 71, 24, Look::Text("Grab"), Some(Cmd::Grab));
        let at = |half: i32| left + 18 * half;
        let y = top + 25;
        push(at(0), y, 35, 24, Look::Art(art::PAD), Some(Cmd::Pad));
        push(at(2), y, 35, 24, Look::Art(art::ANNOT), Some(Cmd::Annotate));
        for (half, name, cmd) in [
            (4, "Crop", Some(Cmd::Crop)),
            (7, "UnCrop", Some(Cmd::Uncrop)),
            (10, "ACrop", Some(Cmd::AutoCrop)),
            (13, "Mask", None),
        ] {
            push(at(half), y, 53, 24, Look::Text(name), cmd);
        }
        push(at(16), y, 71, 24, Look::Text("About XV"), Some(Cmd::About));
        push(at(20), y, 71, 24, Look::Text("Quit"), Some(Cmd::Quit));

        // Menu buttons.
        let mx = w - 6 - 114 * 3;
        let menus = std::array::from_fn(|i| {
            let i = i as i32;
            if i < 4 {
                Area::new(mx + 86 * i, 5, 84, 19)
            } else {
                Area::new(mx + 114 * (i - 4), 26, 112, 19)
            }
        });

        Self {
            w,
            list,
            count: Area::new(rx, list.y - 1 + list.h - (chigh + 5), 71, chigh + 6),
            logo: Area::new(5, 5, (mx - 10).max(40), 40),
            menus,
            buttons,
            frame: Area::new(left - 1, top - 1, 12 * 36 + 1, 2 * 25 + 1),
            top: top - 5,
        }
    }
}

impl App {
    fn menu_items(&self, which: usize) -> Vec<Item<Cmd>> {
        let check = |mut i: Item<Cmd>, on: bool| {
            i.checked = on;
            i
        };
        let show = |label, key, d| check(item(label, key, Cmd::Show(d)), self.display == d);
        match which {
            0 => vec![
                show("Raw", "r", Display::Raw),
                show("Dithered", "d", Display::Dithered),
                show("Smooth", "s", Display::Smooth),
                separator(),
                disabled("Read/Write Colors", ""),
                separator(),
                disabled("Normal Colors", ""),
                disabled("Perfect Colors", ""),
                disabled("Use Own Colormap", ""),
                disabled("Use Std. Colormap", ""),
            ],
            1 => vec![
                check(item("8-bit mode", "M-8", Cmd::Mode8(true)), self.mode8),
                check(item("24-bit mode", "M-8", Cmd::Mode8(false)), !self.mode8),
                separator(),
                check(item("Lock current mode", "", Cmd::LockMode), self.lock_mode),
                separator(),
                item("Quick 24->8", "", Cmd::Reduce { quick: true }),
                item("Slow 24->8", "", Cmd::Reduce { quick: false }),
                item("Best 24->8", "", Cmd::Reduce { quick: false }),
            ],
            2 => vec![
                item("Undo", "^z", Cmd::Undo),
                item("Redo", "^y", Cmd::Redo),
                item("Undo All", "M-u", Cmd::UndoAll),
                separator(),
                item("Blur", "M-b", Cmd::Alg(A::Blur)),
                item("Sharpen", "M-s", Cmd::Alg(A::Sharpen)),
                item("Edge Detect", "M-e", Cmd::Alg(A::Edge)),
                item("Emboss", "M-m", Cmd::Alg(A::Emboss)),
                item("Oil Painting", "M-o", Cmd::Alg(A::Oil)),
                item("Blend", "M-B", Cmd::Blend),
                item("Copy Rotate...", "M-t", Cmd::CopyRotate),
                item("Clear Rotate...", "M-T", Cmd::ClearRotate),
                item("Pixelize", "M-p", Cmd::Alg(A::Pixelize)),
                item("Spread", "M-S", Cmd::Alg(A::Spread)),
                item("DeSpeckle", "M-k", Cmd::Alg(A::Despeckle)),
            ],
            3 => [
                "Undo All", "FLmask", "Q0mask", "WIN", "MEKO", "CPmask", "RGB", "BitRev.",
                "ColRev.",
            ]
            .into_iter()
            .map(|l| disabled(l, ""))
            .collect(),
            // Wayland does not let ordinary programs draw on the desktop.
            4 => vec![
                check(disabled("Window", ""), true),
                disabled("Root: tiled", ""),
                disabled("Root: centered", ""),
            ],
            5 => vec![
                item("Visual Schnauzer", "^v", Cmd::Browser),
                check(
                    item("Thumbnail Sidebar", "b", Cmd::Sidebar),
                    self.sidebar.open,
                ),
                item("Color Editor", "e", Cmd::ColorEditor),
                item("Image Info", "i", Cmd::Info),
                item("Image Comments", "^c", Cmd::Comments),
                item("Text View", "^t", Cmd::TextView),
                separator(),
                item("About XV", "^a", Cmd::About),
                item("XV Keyboard Help", "", Cmd::KeyHelp),
            ],
            _ => vec![
                item("Normal", "n", Cmd::Normal),
                item("Max Size", "m", Cmd::Max),
                item("Maxpect", "M", Cmd::Maxpect),
                item("Double Size", ">", Cmd::Double),
                item("Half Size", "<", Cmd::Half),
                item("10% Larger", ".", Cmd::Grow),
                item("10% Smaller", ",", Cmd::Shrink),
                separator(),
                item("Set Size", "S", Cmd::SetSize),
                item("Re-Aspect", "a", Cmd::ReAspect),
                item("4x3", "4", Cmd::FourByThree),
                item("Int. Expand", "I", Cmd::IntExpand),
                separator(),
                check(item("Keep Window Size", "w", Cmd::KeepSize), self.keep_size),
            ],
        }
    }

    pub(crate) fn draw_controls(&mut self, c: &mut Canvas) {
        self.controls.size = (c.width(), c.height());
        let l = Layout::new(self.controls.size);
        let chigh = FONT.height();

        // Logo plate.
        widgets::button(c, l.logo, &Face::Art(original_art::XV_LOGO), false, true);

        for (i, area) in l.menus.iter().enumerate() {
            widgets::menu_button(c, *area, MENUS[i], i != 3);
        }

        let files = &self.files;
        self.controls.list.selected = self.current;
        self.controls.list.draw(
            c,
            l.list,
            |i| Row {
                icon: Icon::File,
                text: file_name(&files[i]),
            },
            files.len(),
        );

        // File count, sunk into the right-hand column.
        let n = l.count;
        c.rect(n.x, n.y, n.w, n.h, FG);
        c.bevel(n.x + 1, n.y + 1, n.w - 2, n.h - 2, 2, false);
        let plural = if files.len() == 1 { "" } else { "s" };
        let count = format!("{} file{plural}", files.len());
        c.centred(n.x + n.w / 2, n.y + n.h / 2 + 1, &count, FG, false);

        c.rect(l.frame.x, l.frame.y, l.frame.w, l.frame.h, FG);
        for (i, b) in l.buttons.iter().enumerate() {
            let face = match b.look {
                Look::Text(s) => Face::Text(s),
                Look::Art(a) => Face::Art(a),
            };
            let lit = self.controls.pressed == Some(i)
                && b.area
                    .contains(self.controls.pointer.0, self.controls.pointer.1);
            widgets::button(c, b.area, &face, lit, b.cmd.is_some());
        }

        // The two message lines, between ruled bevels.
        let y = l.top - (chigh + 4) * 2 - 2;
        c.fill(0, y + 1, l.w, (chigh + 4) * 2 + 1, BG);
        for line in [y, y + chigh + 4, y + (chigh + 4) * 2] {
            c.fill(0, line, l.w, 1, FG);
            c.fill(0, line + 1, l.w, 1, LO);
            c.fill(0, line + 2, l.w, 1, HI);
        }
        c.text(10, y + FONT.ascent + 3, &self.status[0]);
        c.text(10, y + FONT.ascent + chigh + 7, &self.status[1]);

        if let Some(m) = &self.controls.menu {
            let items = self.menu_items(m.which);
            let area = widgets::menu_area(l.menus[m.which], &items, c.width(), c.height());
            widgets::menu(c, area, &items, m.hover);
        }
    }

    /// Menu item under the pointer, if a menu is open.
    fn hit_menu(&self, l: &Layout, x: i32, y: i32) -> Option<(usize, Cmd)> {
        let m = self.controls.menu.as_ref()?;
        let items = self.menu_items(m.which);
        let (w, h) = self.controls.size;
        let area = widgets::menu_area(l.menus[m.which], &items, w, h);
        let n = widgets::menu_hit(area, &items, x, y)?;
        Some((n, items[n].value?))
    }

    pub(crate) fn controls_event(&mut self, event: Event) -> bool {
        if let Event::Resize { w, h } = event {
            self.controls.size = (w as i32, h as i32);
            return true;
        }
        let l = Layout::new(self.controls.size);
        match event {
            Event::Move { x, y } => {
                self.controls.pointer = (x, y);
                let hover = self.hit_menu(&l, x, y).map(|(n, _)| n);
                if let Some(m) = &mut self.controls.menu {
                    m.hover = hover;
                    return true;
                }
                self.controls.list.drag(l.list, self.files.len(), y);
                true
            }
            Event::Press {
                button: Button::Left,
                x,
                y,
            } => {
                self.controls.pointer = (x, y);
                if self.controls.menu.is_some() {
                    let hit = self.hit_menu(&l, x, y);
                    self.controls.menu = None;
                    if let Some((_, cmd)) = hit {
                        self.run(cmd);
                    }
                    return true;
                }
                if let Some(which) = l.menus.iter().position(|a| a.contains(x, y)) {
                    // FLmask is not implemented.
                    if which != 3 {
                        self.controls.menu = Some(Menu { which, hover: None });
                    }
                    return true;
                }
                match self.controls.list.press(l.list, self.files.len(), x, y) {
                    ListHit::Row(n) => {
                        self.select(n);
                        return true;
                    }
                    ListHit::Scrolled => return true,
                    ListHit::None => {}
                }
                self.controls.pressed = l
                    .buttons
                    .iter()
                    .position(|b| b.cmd.is_some() && b.area.contains(x, y));
                true
            }
            Event::Release {
                button: Button::Left,
                x,
                y,
            } => {
                self.controls.list.release();
                if let Some((_, cmd)) = self.hit_menu(&l, x, y) {
                    // Press-drag-release selection.
                    self.controls.menu = None;
                    self.run(cmd);
                } else if let Some(i) = self.controls.pressed.take() {
                    let b = &l.buttons[i];
                    if b.area.contains(x, y) {
                        if let Some(cmd) = b.cmd {
                            self.run(cmd);
                        }
                    }
                }
                true
            }
            Event::Press {
                button: Button::Right,
                ..
            } => {
                if self.is_open(Window::Image) {
                    self.hide(Window::Controls);
                }
                true
            }
            Event::Wheel { lines, .. } => {
                self.controls
                    .list
                    .scroll_by(l.list, self.files.len(), i64::from(lines));
                true
            }
            Event::Key { key, ctrl, alt } => {
                if key == Key::Escape {
                    return self.controls.menu.take().is_some();
                }
                if self.controls.list.key(l.list, self.files.len(), key) {
                    if let Some(n) = self.controls.list.selected {
                        self.select(n);
                    }
                    return true;
                }
                self.shortcut(key, ctrl, alt)
            }
            _ => false,
        }
    }
}
