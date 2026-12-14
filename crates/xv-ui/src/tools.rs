//! The smaller windows: colour editor, the dialogs that ask for numbers or
//! text, and the text viewer. They share one window.

use xv_core::ops::{self, Adjust};
use xv_core::{Image, Rect, Rgb};

use crate::app::{file_name, App};
use crate::canvas::{Area, Canvas, BG, FG, FONT, HI, LO, MONO, WHITE};
use crate::widgets::{self, Face};
use crate::{Button, Event, Key, Window};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    Colors,
    Size,
    Pad,
    Annotate,
    /// `true` clears the corners, as "Clear Rotate" does.
    Rotate(bool),
    Grab,
    Text,
    Hex,
    Comments,
}

impl Tool {
    fn viewer(self) -> bool {
        matches!(self, Self::Text | Self::Hex | Self::Comments)
    }

    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Colors => "xv color editor",
            Self::Size => "xv set size",
            Self::Pad => "xv pad",
            Self::Annotate => "xv annotate",
            Self::Rotate(false) => "xv copy rotate",
            Self::Rotate(true) => "xv clear rotate",
            Self::Grab => "xv grab",
            Self::Text => "xv text view",
            Self::Hex => "xv hex view",
            Self::Comments => "xv comments",
        }
    }
}

struct Slider {
    label: &'static str,
    limit: i32,
    value: i32,
}

struct Field {
    label: &'static str,
    value: String,
}

#[derive(Default)]
pub(crate) struct Form {
    pub tool: Option<Tool>,
    sliders: Vec<Slider>,
    fields: Vec<Field>,
    buttons: Vec<&'static str>,
    /// Lines of the text viewer.
    lines: Vec<String>,
    scroll: usize,
    focus: usize,
    drag: Option<usize>,
    size: (i32, i32),
}

struct Layout {
    sliders: Vec<Area>,
    fields: Vec<Area>,
    buttons: Vec<Area>,
    text: Area,
}

impl Form {
    fn layout(&self) -> Layout {
        let (w, h) = (self.size.0.max(360), self.size.1.max(300));
        let sliders: Vec<Area> = (0..self.sliders.len() as i32)
            .map(|i| Area::new(100, 12 + i * 26, w - 160, 16))
            .collect();
        let top = 12 + sliders.len() as i32 * 26;
        let fields = (0..self.fields.len() as i32)
            .map(|i| Area::new(100, top + i * 30, w - 120, FONT.line_height() + 5))
            .collect();
        // Buttons fill rows of four along the bottom.
        let rows = (self.buttons.len() as i32 + 3) / 4;
        let buttons = (0..self.buttons.len() as i32)
            .map(|i| {
                let (row, col) = (i / 4, i % 4);
                Area::new(10 + col * 86, h - 8 - (rows - row) * 32, 80, 24)
            })
            .collect();
        Layout {
            sliders,
            fields,
            buttons,
            text: Area::new(8, 8, w - 16, h - rows * 32 - 20),
        }
    }
}

/// `#rrggbb` or one of a few colour names.
fn colour(text: &str) -> Option<Rgb> {
    let t = text.trim().to_ascii_lowercase();
    if let Some(hex) = t.strip_prefix('#') {
        let v = u32::from_str_radix(hex, 16)
            .ok()
            .filter(|_| hex.len() == 6)?;
        return Some([(v >> 16) as u8, (v >> 8) as u8, v as u8]);
    }
    Some(match t.as_str() {
        "black" => [0; 3],
        "white" => [255; 3],
        "grey" | "gray" => [128; 3],
        "red" => [255, 0, 0],
        "green" => [0, 255, 0],
        "blue" => [0, 0, 255],
        "yellow" => [255, 255, 0],
        "cyan" => [0, 255, 255],
        "magenta" => [255, 0, 255],
        _ => return None,
    })
}

/// A number of pixels, or a percentage of `of`.
fn length(text: &str, of: u32) -> Option<u32> {
    let t = text.trim();
    let v = match t.strip_suffix('%') {
        Some(p) => (p.trim().parse::<f64>().ok()? * f64::from(of) / 100.0).round(),
        None => t.parse::<f64>().ok()?,
    };
    (1.0..=16384.0).contains(&v).then_some(v as u32)
}

/// Draw `text` onto a copy of the picture with its top left corner at `at`.
fn stamp(img: &Image, text: &str, at: (u32, u32), zoom: u32, ink: Rgb) -> Image {
    let w = FONT.width(text).max(1) as u32;
    let h = FONT.height() as u32;
    let mut c = Canvas::new(w + 2, h);
    c.text_in(&FONT, 1, FONT.ascent, text, FG, false);
    let mut out = img.clone();
    let (iw, ih) = (img.width(), img.height());
    let drawn = c.pixels();
    for y in 0..h * zoom {
        for x in 0..(w + 2) * zoom {
            let (px, py) = (at.0 + x, at.1 + y);
            let from = (y / zoom * (w + 2) + x / zoom) as usize;
            if px < iw && py < ih && drawn.get(from) == Some(&FG) {
                out.pixels_mut()[(py * iw + px) as usize] = ink;
            }
        }
    }
    out
}

const TEXT_LIMIT: usize = 1 << 20;

fn text_lines(data: &[u8]) -> Vec<String> {
    let data = &data[..data.len().min(TEXT_LIMIT)];
    let mut out = Vec::new();
    for line in data.split(|&b| b == b'\n') {
        let shown: Vec<char> = line
            .iter()
            .flat_map(|&b| match b {
                b'\t' => vec![' '; 4],
                32..=126 | 160.. => vec![char::from(b)],
                b'\r' => vec![],
                _ => vec!['.'],
            })
            .collect();
        if shown.is_empty() {
            out.push(String::new());
        }
        out.extend(shown.chunks(512).map(|c| c.iter().collect()));
    }
    out
}

fn hex_lines(data: &[u8]) -> Vec<String> {
    data[..data.len().min(TEXT_LIMIT / 4)]
        .chunks(16)
        .enumerate()
        .map(|(i, row)| {
            let mut line = format!("{:06x} ", i * 16);
            for n in 0..16 {
                match row.get(n) {
                    Some(b) => line.push_str(&format!("{b:02x} ")),
                    None => line.push_str("   "),
                }
            }
            line.extend(row.iter().map(|&b| match b {
                32..=126 => char::from(b),
                _ => '.',
            }));
            line
        })
        .collect()
}

impl App {
    pub(crate) fn open_tool(&mut self, tool: Tool) {
        let size = self
            .picture
            .as_ref()
            .map(|p| (p.image.width(), p.image.height()));
        let current = self.current.and_then(|i| self.files.get(i)).cloned();
        let needs_picture = !matches!(
            tool,
            Tool::Grab | Tool::Text | Tool::Hex | Tool::Comments | Tool::Colors
        );
        if needs_picture && size.is_none() {
            self.say("Load an image first.");
            return;
        }
        let (w, h) = size.unwrap_or((1, 1));
        let mut form = Form {
            tool: Some(tool),
            size: self.form.size,
            ..Form::default()
        };
        let field = |label, value: String| Field { label, value };
        match tool {
            Tool::Colors => {
                let a = self.adjust;
                form.sliders = [
                    ("Brightness", 100, a.brightness),
                    ("Contrast", 100, a.contrast),
                    ("Gamma", 100, a.gamma),
                    ("Saturation", 100, a.saturation),
                    ("Hue", 180, a.hue),
                    ("Red", 100, a.red),
                    ("Green", 100, a.green),
                    ("Blue", 100, a.blue),
                ]
                .into_iter()
                .map(|(label, limit, value)| Slider {
                    label,
                    limit,
                    value,
                })
                .collect();
                form.buttons = vec![
                    "Apply", "Reset", "HistEq", "MaxCont", "Grey", "Invert", "Close",
                ];
            }
            Tool::Size => {
                form.fields = vec![
                    field("Width:", w.to_string()),
                    field("Height:", h.to_string()),
                ];
                form.buttons = vec!["Ok", "Close"];
            }
            Tool::Pad => {
                form.fields = vec![
                    field("Width:", w.to_string()),
                    field("Height:", h.to_string()),
                    field("Color:", "black".into()),
                ];
                form.buttons = vec!["Ok", "Close"];
            }
            Tool::Annotate => {
                form.fields = vec![
                    field("Text:", String::new()),
                    field("Color:", "white".into()),
                    field("Size:", "2".into()),
                ];
                form.buttons = vec!["Ok", "Close"];
            }
            Tool::Rotate(_) => {
                form.fields = vec![field("Degrees:", "5".into())];
                form.buttons = vec!["Ok", "Close"];
            }
            Tool::Grab => {
                form.fields = vec![field("Delay (s):", "1".into())];
                form.buttons = vec!["Screen", "Region", "Close"];
            }
            Tool::Text | Tool::Hex | Tool::Comments => {
                let Some(path) = current else {
                    self.say("No file to view.");
                    return;
                };
                let data = match xv_core::read(&path) {
                    Ok(d) => d,
                    Err(e) => {
                        self.say(format!("Couldn't read '{}': {e}", file_name(&path)));
                        return;
                    }
                };
                form.lines = match tool {
                    Tool::Hex => hex_lines(&data),
                    Tool::Text => text_lines(&data),
                    _ => {
                        let found = xv_core::comments(&data);
                        if found.is_empty() {
                            vec!["This file has no comments.".into()]
                        } else {
                            text_lines(found.join("\n\n").as_bytes())
                        }
                    }
                };
                form.buttons = vec!["Text", "Hex", "Comments", "Close"];
            }
        }
        self.form = form;
        self.show(Window::Tool);
    }

    /// Reload a viewer when the file changes.
    pub(crate) fn refresh_tool(&mut self) {
        if let Some(t) = self.form.tool.filter(|t| t.viewer()) {
            if self.is_open(Window::Tool) {
                self.open_tool(t);
            }
        }
    }

    fn close_tool(&mut self) {
        self.hide(Window::Tool);
    }

    fn set_adjust(&mut self) {
        let v: Vec<i32> = self.form.sliders.iter().map(|s| s.value).collect();
        if let [brightness, contrast, gamma, saturation, hue, red, green, blue] = v[..] {
            self.adjust = Adjust {
                brightness,
                contrast,
                gamma,
                saturation,
                hue,
                red,
                green,
                blue,
            };
            self.generation += 1;
        }
    }

    fn reset_sliders(&mut self) {
        for s in &mut self.form.sliders {
            s.value = 0;
        }
        self.set_adjust();
    }

    fn press_button(&mut self, label: &str) {
        let Some(tool) = self.form.tool else { return };
        let value = |i: usize| {
            self.form
                .fields
                .get(i)
                .map(|f| f.value.clone())
                .unwrap_or_default()
        };
        let (first, second, third) = (value(0), value(1), value(2));
        let size = self
            .picture
            .as_ref()
            .map(|p| (p.image.width(), p.image.height()));
        let (iw, ih) = size.unwrap_or((1, 1));
        match (tool, label) {
            (_, "Close") => self.close_tool(),
            (_, "Text") => self.open_tool(Tool::Text),
            (_, "Hex") => self.open_tool(Tool::Hex),
            (_, "Comments") => self.open_tool(Tool::Comments),
            (Tool::Colors, "Reset") => self.reset_sliders(),
            (Tool::Colors, "Apply") => {
                let a = self.adjust;
                self.reset_sliders();
                self.edit(|i| ops::adjust(i, a));
                self.say("Colour changes applied.");
            }
            (Tool::Colors, "HistEq") => self.edit(ops::equalize),
            (Tool::Colors, "MaxCont") => self.edit(ops::normalize),
            (Tool::Colors, "Grey") => self.edit(ops::greyscale),
            (Tool::Colors, "Invert") => self.edit(ops::invert),
            (Tool::Size, "Ok") => match (length(&first, iw), length(&second, ih)) {
                (Some(w), Some(h)) => {
                    self.set_view_size(w.into(), h.into());
                    self.close_tool();
                }
                _ => self.say("Sizes are pixels, or percentages like 50%."),
            },
            (Tool::Pad, "Ok") => {
                match (length(&first, iw), length(&second, ih), colour(&third)) {
                    (Some(w), Some(h), Some(c))
                        if u64::from(w) * u64::from(h) <= xv_core::MAX_PIXELS =>
                    {
                        // Centre the picture, cutting it down if the new size is smaller.
                        self.edit(|img| {
                            let blank = Image::filled(w, h, c);
                            let cut = ops::crop(
                                img,
                                Rect {
                                    x: img.width().saturating_sub(w) / 2,
                                    y: img.height().saturating_sub(h) / 2,
                                    w,
                                    h,
                                },
                            );
                            let inner = cut.as_ref().unwrap_or(img);
                            let x = (w - inner.width().min(w)) / 2;
                            let y = (h - inner.height().min(h)) / 2;
                            ops::paste(&blank, inner, x, y, 256)
                        });
                        self.close_tool();
                    }
                    _ => self.say("Pad needs a width, a height and a colour like #336699."),
                }
            }
            (Tool::Annotate, "Ok") => {
                let zoom = third.trim().parse::<u32>().ok().filter(|z| *z >= 1);
                match (colour(&second), zoom) {
                    (Some(ink), Some(zoom)) if !first.is_empty() => {
                        let zoom = zoom.min(64);
                        // At the selection, or else in the middle.
                        let at = self.view.selection.map_or_else(
                            || {
                                let w = FONT.width(&first) as u32 * zoom;
                                let h = FONT.height() as u32 * zoom;
                                (iw.saturating_sub(w) / 2, ih.saturating_sub(h) / 2)
                            },
                            |s| (s.x, s.y),
                        );
                        self.edit(|img| stamp(img, &first, at, zoom, ink));
                    }
                    _ => self.say("Annotate needs some text, a colour and a size."),
                }
            }
            (Tool::Rotate(clear), "Ok") => match first.trim().parse::<f64>() {
                Ok(d) if d.is_finite() => {
                    let area = self.view.selection;
                    self.edit(|i| {
                        ops::rotate_angle(i, area.unwrap_or_else(|| i.bounds()), d, clear)
                    });
                }
                _ => self.say("Enter an angle in degrees."),
            },
            (Tool::Grab, "Screen" | "Region") => match first.trim().parse::<u64>() {
                Ok(delay) if delay <= 60 => {
                    self.schedule_grab(delay, label == "Region");
                }
                _ => self.say("Delay is 0 to 60 seconds."),
            },
            _ => {}
        }
    }

    pub(crate) fn draw_tool(&mut self, c: &mut Canvas) {
        self.form.size = (c.width(), c.height());
        let l = self.form.layout();
        let f = &self.form;
        for (s, a) in f.sliders.iter().zip(&l.sliders) {
            let base = a.y + FONT.ascent + 1;
            c.text(a.x - 8 - FONT.width(s.label), base, s.label);
            c.fill(a.x, a.y, a.w, a.h, LO);
            c.rect(a.x - 1, a.y - 1, a.w + 1, a.h + 1, FG);
            c.fill(a.x + a.w / 2, a.y, 1, a.h, HI);
            let travel = a.w - 12;
            let x = a.x + (s.value + s.limit) * travel / (2 * s.limit);
            c.fill(x, a.y, 12, a.h, BG);
            c.rect(x, a.y, 11, a.h - 1, FG);
            c.bevel(x + 1, a.y + 1, 9, a.h - 3, 2, true);
            c.text(a.x + a.w + 10, base, &s.value.to_string());
        }
        for (i, (field, a)) in f.fields.iter().zip(&l.fields).enumerate() {
            let base = a.y + 3 + FONT.ascent;
            c.text(a.x - 8 - FONT.width(field.label), base, field.label);
            c.fill(a.x, a.y, a.w, a.h, WHITE);
            c.rect(a.x - 1, a.y - 1, a.w + 1, a.h + 1, FG);
            let shown = crate::files::tail(&field.value, a.w - 10);
            c.text(a.x + 3, base, &shown);
            if i == f.focus {
                c.fill(a.x + 4 + FONT.width(&shown), a.y + 3, 1, a.h - 6, FG);
            }
        }
        if f.tool.is_some_and(Tool::viewer) {
            let a = l.text;
            c.fill(a.x, a.y, a.w, a.h, WHITE);
            c.rect(a.x - 1, a.y - 1, a.w + 1, a.h + 1, FG);
            let line = MONO.height();
            c.clipped(a, |c| {
                for (i, text) in f
                    .lines
                    .iter()
                    .skip(f.scroll)
                    .take((a.h / line) as usize)
                    .enumerate()
                {
                    let y = a.y + 2 + i as i32 * line + MONO.ascent;
                    c.text_in(&MONO, a.x + 4, y, text, FG, false);
                }
            });
        }
        for (label, a) in f.buttons.iter().zip(&l.buttons) {
            widgets::button(c, *a, &Face::Text(label), false, true);
        }
        if !f.tool.is_some_and(Tool::viewer) {
            let y = l.buttons.first().map_or(c.height(), |a| a.y) - 10;
            c.text(10, y, &self.status[0]);
        }
    }

    fn slide_to(&mut self, i: usize, x: i32) {
        let l = self.form.layout();
        let (Some(a), Some(s)) = (l.sliders.get(i), self.form.sliders.get_mut(i)) else {
            return;
        };
        let travel = (a.w - 12).max(1);
        let at = (x - a.x - 6).clamp(0, travel);
        s.value = (at * 2 * s.limit + travel / 2) / travel - s.limit;
        self.set_adjust();
    }

    fn scroll_text(&mut self, by: i64) {
        let rows = (self.form.layout().text.h / MONO.height()).max(1) as usize;
        let max = self.form.lines.len().saturating_sub(rows) as i64;
        self.form.scroll = (self.form.scroll as i64 + by).clamp(0, max) as usize;
    }

    pub(crate) fn tool_event(&mut self, event: Event) -> bool {
        if let Event::Resize { w, h } = event {
            self.form.size = (w as i32, h as i32);
            return true;
        }
        let l = self.form.layout();
        match event {
            Event::Press {
                button: Button::Left,
                x,
                y,
            } => {
                if let Some(i) = l.sliders.iter().position(|a| a.contains(x, y)) {
                    self.form.drag = Some(i);
                    self.slide_to(i, x);
                } else if let Some(i) = l.fields.iter().position(|a| a.contains(x, y)) {
                    self.form.focus = i;
                } else if let Some(i) = l.buttons.iter().position(|a| a.contains(x, y)) {
                    if let Some(label) = self.form.buttons.get(i).copied() {
                        self.press_button(label);
                    }
                }
                true
            }
            Event::Move { x, .. } => match self.form.drag {
                Some(i) => {
                    self.slide_to(i, x);
                    true
                }
                None => false,
            },
            Event::Release { .. } => {
                self.form.drag = None;
                true
            }
            Event::Wheel { x, y, lines } => {
                if let Some(i) = l.sliders.iter().position(|a| a.contains(x, y)) {
                    if let Some(s) = self.form.sliders.get_mut(i) {
                        s.value = (s.value - lines.signum()).clamp(-s.limit, s.limit);
                        self.set_adjust();
                    }
                } else {
                    self.scroll_text(lines.into());
                }
                true
            }
            Event::Key { key, ctrl, alt } => {
                let page = i64::from(l.text.h / MONO.height()) - 1;
                match key {
                    Key::Escape => self.close_tool(),
                    Key::Tab => {
                        self.form.focus = (self.form.focus + 1) % self.form.fields.len().max(1);
                    }
                    Key::Enter => {
                        let primary = self.form.buttons.first().copied();
                        if let (Some(label), false) = (primary, self.form.fields.is_empty()) {
                            self.press_button(label);
                        }
                    }
                    Key::Up => self.scroll_text(-1),
                    Key::Down => self.scroll_text(1),
                    Key::PageUp => self.scroll_text(-page),
                    Key::PageDown => self.scroll_text(page),
                    Key::Home => self.scroll_text(-(TEXT_LIMIT as i64)),
                    Key::End => self.scroll_text(TEXT_LIMIT as i64),
                    Key::Backspace => {
                        if let Some(f) = self.form.fields.get_mut(self.form.focus) {
                            f.value.pop();
                        }
                    }
                    Key::Char(ch) if !ctrl && !alt && !ch.is_control() => {
                        if let Some(f) = self.form.fields.get_mut(self.form.focus) {
                            if f.value.len() < 200 {
                                f.value.push(ch);
                            }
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
