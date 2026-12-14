//! Drive the UI with synthetic input, as the Wayland shell would.

use std::path::PathBuf;

use xv_core::{Image, SaveFormat};
use xv_ui::{App, Button, Event, Key, Window};

struct Fixture {
    dir: PathBuf,
    files: Vec<PathBuf>,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("xvr-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let files = [(40, 30), (30, 50), (64, 64)]
            .iter()
            .enumerate()
            .map(|(n, &(w, h))| {
                let path = dir.join(format!("{n}.png"));
                let img = Image::from_fn(w, h, |x, y| [(x * 4) as u8, (y * 4) as u8, 50]);
                xv_core::save(&img, &path, SaveFormat::Png, false).unwrap();
                path
            })
            .collect();
        Self { dir, files }
    }

    fn app(&self) -> App {
        let mut app = App::new(self.files.clone());
        app.set_screen_size(1920, 1080);
        app.start();
        app.take_resize();
        app
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn key(app: &mut App, window: Window, key: Key) {
    app.handle(
        window,
        Event::Key {
            key,
            ctrl: false,
            alt: false,
        },
    );
}

fn click(app: &mut App, window: Window, x: i32, y: i32) {
    let button = Button::Left;
    app.handle(window, Event::Press { button, x, y });
    app.handle(window, Event::Release { button, x, y });
}

/// The size the image window has been asked to take.
fn resized(app: &mut App) -> (u32, u32) {
    app.take_resize().expect("a resize request")
}

fn window_is(app: &mut App, w: u32, h: u32) {
    app.handle(Window::Image, Event::Resize { w, h });
}

fn drag(app: &mut App, from: (i32, i32), to: (i32, i32)) {
    let button = Button::Left;
    let ((x0, y0), (x, y)) = (from, to);
    app.handle(
        Window::Image,
        Event::Press {
            button,
            x: x0,
            y: y0,
        },
    );
    app.handle(Window::Image, Event::Move { x, y });
    app.handle(Window::Image, Event::Release { button, x, y });
}

#[test]
fn the_window_takes_each_pictures_size() {
    let f = Fixture::new("nav");
    let mut app = f.app();
    key(&mut app, Window::Image, Key::Char(' '));
    assert_eq!(resized(&mut app), (30, 50));
    key(&mut app, Window::Image, Key::Char('t'));
    assert_eq!(resized(&mut app), (50, 30));
    // Opening the controls changes nothing.
    key(&mut app, Window::Image, Key::Char('?'));
    assert_eq!(app.take_resize(), None);
    // Too big for the screen: shrunk, with the same shape.
    let wide = f.dir.join("wide.png");
    xv_core::save(
        &Image::filled(400, 200, [9; 3]),
        &wide,
        SaveFormat::Png,
        false,
    )
    .unwrap();
    let mut app = App::new(vec![wide]);
    app.set_screen_size(100, 100);
    app.start();
    assert_eq!(resized(&mut app), (55, 27));
}

#[test]
fn the_window_size_can_be_kept() {
    let f = Fixture::new("keep");
    let mut app = f.app();
    window_is(&mut app, 200, 150);
    key(&mut app, Window::Image, Key::Char('w'));
    key(&mut app, Window::Image, Key::Char(' '));
    assert_eq!(app.title(Window::Image), "xv 1.png");
    assert_eq!(app.take_resize(), None);
    // Turning it off again fits the window to the picture at once.
    key(&mut app, Window::Image, Key::Char('w'));
    assert_eq!(resized(&mut app), (30, 50));
}

#[test]
fn zoom_rotate_and_drag_to_crop() {
    let f = Fixture::new("crop");
    let mut app = f.app();
    window_is(&mut app, 200, 150);
    key(&mut app, Window::Image, Key::Char('>'));
    assert_eq!(resized(&mut app), (80, 60));
    key(&mut app, Window::Image, Key::Char('t'));
    assert_eq!(resized(&mut app), (30, 40));

    drag(&mut app, (5, 5), (14, 24));
    // The rectangle is drawn on the picture.
    let drawn = app.render(Window::Image, 30, 40);
    assert_eq!(drawn.pixels()[5 * 30 + 5], 0);
    key(&mut app, Window::Image, Key::Char('c'));
    assert_eq!(resized(&mut app), (10, 20));
    key(&mut app, Window::Image, Key::Char('u'));
    assert_eq!(resized(&mut app), (30, 40));
}

#[test]
fn a_selection_follows_a_centred_picture() {
    let f = Fixture::new("centred");
    let mut app = f.app();
    // The 40x30 picture sits at (80, 60).
    window_is(&mut app, 200, 150);
    drag(&mut app, (90, 70), (99, 79));
    key(&mut app, Window::Image, Key::Char('c'));
    key(&mut app, Window::Image, Key::Char('n'));
    assert_eq!(resized(&mut app), (10, 10));
}

#[test]
fn closing_the_picture_keeps_the_controls() {
    let f = Fixture::new("close");
    let mut app = f.app();
    key(&mut app, Window::Image, Key::Char('?'));
    app.handle(Window::Image, Event::Close);
    assert!(!app.quit_requested() && app.is_open(Window::Controls));
    app.render(Window::Controls, 440, 348);
    // "Next" brings the picture window back.
    click(&mut app, Window::Controls, 398, 62);
    assert!(app.is_open(Window::Image));
    app.handle(Window::Image, Event::Close);
    app.handle(Window::Controls, Event::Close);
    assert!(app.quit_requested());
}

#[test]
fn controls_buttons_and_menus_work() {
    let f = Fixture::new("controls");
    let mut app = f.app();
    key(&mut app, Window::Image, Key::Char('?'));
    assert!(app.is_open(Window::Controls));
    app.render(Window::Controls, 440, 348);
    // "Next" heads the right-hand column.
    click(&mut app, Window::Controls, 398, 62);
    assert_eq!(app.title(Window::Image), "xv 1.png");
    // Image Size menu, then "Double Size".
    window_is(&mut app, 200, 150);
    app.take_resize();
    click(&mut app, Window::Controls, 380, 35);
    click(&mut app, Window::Controls, 360, 103);
    assert_eq!(resized(&mut app), (60, 100));
    click(&mut app, Window::Controls, 400, 334);
    assert!(app.quit_requested());
}

#[test]
fn deleting_from_disk_needs_an_explicit_click() {
    let f = Fixture::new("delete");
    let mut app = f.app();
    key(&mut app, Window::Image, Key::Delete);
    app.render(Window::Controls, 440, 348);
    key(&mut app, Window::Controls, Key::Enter);
    key(&mut app, Window::Controls, Key::Escape);
    assert!(f.files[0].exists(), "Enter and Escape must not delete");
    assert_eq!(app.title(Window::Image), "xv 0.png");
}

#[test]
fn saving_over_a_file_asks_first() {
    let f = Fixture::new("save");
    let mut app = f.app();
    let before = std::fs::read(&f.files[0]).unwrap();
    key(&mut app, Window::Image, Key::Char('t'));
    app.handle(
        Window::Image,
        Event::Key {
            key: Key::Char('s'),
            ctrl: true,
            alt: false,
        },
    );
    assert!(app.is_open(Window::Files));
    app.render(Window::Files, 350, 400);
    key(&mut app, Window::Files, Key::Enter);
    assert_eq!(std::fs::read(&f.files[0]).unwrap(), before);
    key(&mut app, Window::Files, Key::Escape);
    assert_eq!(std::fs::read(&f.files[0]).unwrap(), before);
}

#[test]
fn unreadable_files_are_reported_and_skipped() {
    let f = Fixture::new("bad");
    let bad = f.dir.join("bad.png");
    std::fs::write(&bad, b"not an image").unwrap();
    let mut app = App::new(vec![f.files[0].clone(), bad, f.files[1].clone()]);
    app.start();
    key(&mut app, Window::Image, Key::Char(' '));
    assert_eq!(app.title(Window::Image), "xv 1.png");
}

/// Random input must never panic. Only the image and controls windows are
/// poked, so nothing outside the fixture can be loaded, saved or deleted.
#[test]
fn random_input_does_not_panic() {
    let f = Fixture::new("storm");
    let mut app = f.app();
    app.set_screen_size(200, 150);
    let mut seed = 0x1234_5678u64;
    let mut rand = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n) as i32
    };
    let keys = [
        Key::Char(' '),
        Key::Char('t'),
        Key::Char('+'),
        Key::Char('z'),
        Key::Char('1'),
        Key::Left,
        Key::Char('f'),
        Key::Char('h'),
        Key::Char('c'),
        Key::Char('u'),
        Key::Char('C'),
        Key::Char('>'),
        Key::Char('<'),
        Key::Char(','),
        Key::Char('m'),
        Key::Char('I'),
        Key::Char('4'),
        Key::Char('?'),
        Key::Char('i'),
        Key::Backspace,
        Key::Delete,
        Key::Escape,
        Key::Enter,
        Key::Up,
        Key::Down,
        Key::PageDown,
        Key::End,
    ];
    for step in 0..6000 {
        let window = if rand(2) == 0 {
            Window::Image
        } else {
            Window::Controls
        };
        let (x, y) = (rand(480) - 20, rand(380) - 10);
        let button = [Button::Left, Button::Left, Button::Middle, Button::Right][rand(4) as usize];
        let event = match rand(8) {
            6 => Event::Zoom {
                x,
                y,
                amount: (rand(9) - 4) * 120,
            },
            7 => Event::Pan {
                dx: rand(400) - 200,
                dy: rand(400) - 200,
            },
            0 => Event::Press { button, x, y },
            1 => Event::Release { button, x, y },
            2 => Event::Move { x, y },
            3 => Event::Wheel {
                x,
                y,
                lines: rand(9) - 4,
            },
            _ => Event::Key {
                key: keys[rand(keys.len() as u64) as usize],
                ctrl: false,
                alt: rand(8) == 0,
            },
        };
        app.handle(window, event);
        if step % 7 == 0 {
            app.render(Window::Image, 1 + rand(200) as u32, 1 + rand(200) as u32);
            app.render(Window::Controls, 440, 348);
            app.render(Window::Info, 500, 270);
        }
    }
}

fn chord(app: &mut App, ch: char, ctrl: bool, alt: bool) {
    let key = Key::Char(ch);
    app.handle(Window::Image, Event::Key { key, ctrl, alt });
}

fn type_into_tool(app: &mut App, erase: usize, text: &str) {
    for _ in 0..erase {
        key(app, Window::Tool, Key::Backspace);
    }
    for c in text.chars() {
        key(app, Window::Tool, Key::Char(c));
    }
}

#[test]
fn clipboard_clear_and_undo() {
    let f = Fixture::new("clip");
    let mut app = f.app();
    // The window is the picture's size, so positions are picture pixels.
    window_is(&mut app, 40, 30);
    let at =
        |app: &mut App, x: usize, y: usize| app.render(Window::Image, 40, 30).pixels()[y * 40 + x];
    let before = at(&mut app, 30, 20);
    drag(&mut app, (20, 10), (39, 29));
    chord(&mut app, 'd', false, true);
    drag(&mut app, (0, 0), (0, 0));
    assert_eq!(at(&mut app, 30, 20), 0, "cleared");
    chord(&mut app, 'u', false, true);
    assert_eq!(at(&mut app, 30, 20), before, "undone");

    drag(&mut app, (30, 20), (39, 29));
    chord(&mut app, 'c', false, true);
    drag(&mut app, (0, 0), (9, 9));
    chord(&mut app, 'v', false, true);
    drag(&mut app, (0, 0), (0, 0));
    assert_eq!(at(&mut app, 3, 3), at(&mut app, 33, 23), "pasted");
}

#[test]
fn set_size_pad_annotate_and_colour_tools() {
    let f = Fixture::new("tools");
    let mut app = f.app();
    window_is(&mut app, 200, 150);

    key(&mut app, Window::Image, Key::Char('S'));
    assert!(app.is_open(Window::Tool));
    assert_eq!(app.title(Window::Tool), "xv set size");
    app.render(Window::Tool, 480, 380);
    type_into_tool(&mut app, 2, "200%");
    key(&mut app, Window::Tool, Key::Enter);
    assert_eq!(resized(&mut app), (80, 30));

    key(&mut app, Window::Image, Key::Char('P'));
    app.render(Window::Tool, 480, 380);
    type_into_tool(&mut app, 2, "60");
    key(&mut app, Window::Tool, Key::Enter);
    key(&mut app, Window::Image, Key::Char('n'));
    assert_eq!(resized(&mut app), (60, 30), "padded");

    key(&mut app, Window::Image, Key::Char('A'));
    app.render(Window::Tool, 480, 380);
    type_into_tool(&mut app, 0, "Hi");
    key(&mut app, Window::Tool, Key::Enter);
    let annotated = app.render(Window::Image, 60, 30);
    assert!(annotated.pixels().contains(&0xFF_FFFF), "white lettering");

    // Drag the brightness slider to the far right: everything turns white.
    key(&mut app, Window::Image, Key::Char('e'));
    app.render(Window::Tool, 480, 380);
    click(&mut app, Window::Tool, 418, 20);
    let bright = app.render(Window::Image, 60, 30);
    assert!(bright.pixels().iter().all(|&p| p == 0xFF_FFFF));
}

#[test]
fn every_tool_window_draws_at_any_size() {
    let f = Fixture::new("draw");
    let mut app = f.app();
    for (ch, ctrl) in [
        ('e', false),
        ('S', false),
        ('P', false),
        ('A', false),
        ('t', true),
        ('c', true),
        ('g', true),
    ] {
        chord(&mut app, ch, ctrl, false);
        for (w, h) in [(1, 1), (360, 300), (480, 380), (1200, 900)] {
            app.render(Window::Tool, w, h);
            app.handle(Window::Tool, Event::Resize { w, h });
        }
        key(&mut app, Window::Tool, Key::Escape);
        assert!(!app.is_open(Window::Tool), "{ch}");
    }
}

#[test]
fn page_keys_walk_an_animation() {
    let f = Fixture::new("pages");
    // A two-frame 2x1 GIF: black, then white.
    let frame = |index: u8| {
        let code = [0x44 | index << 3, 0x01];
        let mut v = vec![0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2];
        v.extend(code);
        v.push(0);
        v
    };
    let mut gif = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff".to_vec();
    gif.extend(frame(0));
    gif.extend(frame(1));
    gif.push(0x3b);
    let path = f.dir.join("two.gif");
    std::fs::write(&path, gif).unwrap();
    let mut app = App::new(vec![path]);
    app.start();
    assert_eq!(app.title(Window::Image), "xv two.gif (page 1 of 2)");
    key(&mut app, Window::Image, Key::PageDown);
    assert_eq!(app.title(Window::Image), "xv two.gif (page 2 of 2)");
    key(&mut app, Window::Image, Key::PageDown);
    key(&mut app, Window::Image, Key::PageUp);
    assert_eq!(app.title(Window::Image), "xv two.gif (page 1 of 2)");
}

#[test]
fn one_named_file_browses_its_folder_in_natural_order() {
    let f = Fixture::new("folder");
    for name in ["10.png", "3.png"] {
        std::fs::copy(&f.files[0], f.dir.join(name)).unwrap();
    }
    std::fs::write(f.dir.join("notes.txt"), "not a picture").unwrap();
    let mut app = App::new(vec![f.files[1].clone()]);
    app.start();
    assert_eq!(app.title(Window::Image), "xv 1.png");
    for want in ["xv 2.png", "xv 3.png", "xv 10.png", "xv 10.png"] {
        key(&mut app, Window::Image, Key::Right);
        assert_eq!(app.title(Window::Image), want);
    }
    for _ in 0..9 {
        key(&mut app, Window::Image, Key::Left);
    }
    assert_eq!(app.title(Window::Image), "xv 0.png");
}

#[test]
fn zoom_pan_and_select_while_zoomed() {
    let f = Fixture::new("zoom");
    let mut app = f.app();
    // The 40x30 picture fills a 40x30 window.
    window_is(&mut app, 40, 30);
    let whole = app.render(Window::Image, 40, 30);
    for _ in 0..12 {
        app.handle(
            Window::Image,
            Event::Zoom {
                x: 0,
                y: 0,
                amount: 120,
            },
        );
    }
    // Zooming about the top left corner keeps that corner in view.
    let near = app.render(Window::Image, 40, 30);
    assert_eq!(near.pixels()[0], whole.pixels()[0]);
    assert_eq!(app.take_resize(), None, "zooming keeps the window");
    // Drag far to the lower right, then select: the edge is the limit.
    app.handle(
        Window::Image,
        Event::Pan {
            dx: -9999,
            dy: -9999,
        },
    );
    drag(&mut app, (0, 0), (39, 29));
    key(&mut app, Window::Image, Key::Char('c'));
    key(&mut app, Window::Image, Key::Char('n'));
    let (w, h) = resized(&mut app);
    assert!(w < 10 && h < 10, "cropped to the magnified corner: {w}x{h}");
}

#[test]
fn zooming_out_stops_at_fit_and_escape_leaves_full_screen() {
    let f = Fixture::new("full");
    let mut app = f.app();
    window_is(&mut app, 200, 150);
    for _ in 0..8 {
        key(&mut app, Window::Image, Key::Char('-'));
    }
    key(&mut app, Window::Image, Key::Char('1'));
    key(&mut app, Window::Image, Key::Char('f'));
    assert!(app.fullscreen());
    key(&mut app, Window::Image, Key::Escape);
    key(&mut app, Window::Image, Key::Escape);
    assert!(!app.fullscreen());
    // A double click does the same as `f`.
    click(&mut app, Window::Image, 100, 75);
    click(&mut app, Window::Image, 100, 75);
    assert!(app.fullscreen());
    app.handle(Window::Image, Event::Close);
    assert!(!app.fullscreen());
}

/// Wait for background work, as the shell's event loop does.
fn settle(app: &mut App) {
    for _ in 0..2000 {
        app.tick();
        if !app.busy() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("background work never finished");
}

#[test]
fn background_loading_skims_and_skips_bad_files() {
    let f = Fixture::new("async");
    let bad = f.dir.join("bad.png");
    std::fs::write(&bad, b"not an image").unwrap();
    let mut files = vec![bad.clone()];
    files.extend([
        f.files[0].clone(),
        bad,
        f.files[1].clone(),
        f.files[2].clone(),
    ]);
    let mut app = App::new(files);
    app.background_loading();
    app.start();
    settle(&mut app);
    assert_eq!(app.title(Window::Image), "xv 0.png");
    // The unreadable file between is stepped over in both directions.
    key(&mut app, Window::Image, Key::Char(' '));
    settle(&mut app);
    assert_eq!(app.title(Window::Image), "xv 1.png");
    key(&mut app, Window::Image, Key::Backspace);
    settle(&mut app);
    assert_eq!(app.title(Window::Image), "xv 0.png");
    // Keys pressed faster than decoding still count.
    for _ in 0..3 {
        key(&mut app, Window::Image, Key::Char(' '));
    }
    settle(&mut app);
    assert_eq!(app.title(Window::Image), "xv 2.png");
}

#[test]
fn a_file_changed_on_disk_is_read_again() {
    let f = Fixture::new("changed");
    let mut app = f.app();
    app.background_loading();
    key(&mut app, Window::Image, Key::Right);
    settle(&mut app);
    xv_core::save(
        &Image::filled(7, 9, [255; 3]),
        &f.files[0],
        SaveFormat::Png,
        false,
    )
    .unwrap();
    key(&mut app, Window::Image, Key::Left);
    settle(&mut app);
    key(&mut app, Window::Image, Key::Char('n'));
    assert_eq!(resized(&mut app), (7, 9));
}

#[test]
fn the_sidebar_browses_without_moving_the_window() {
    let f = Fixture::new("side");
    let mut app = f.app();
    window_is(&mut app, 40, 30);
    key(&mut app, Window::Image, Key::Char('b'));
    let (w, h) = resized(&mut app);
    assert!(w >= 1000 && h >= 700, "room to browse: {w}x{h}");
    app.render(Window::Image, w, h);
    settle(&mut app);
    app.render(Window::Image, w, h);
    // The third row of the column.
    click(&mut app, Window::Image, 50, 200);
    assert_eq!(app.title(Window::Image), "xv 2.png");
    key(&mut app, Window::Image, Key::Up);
    assert_eq!(app.title(Window::Image), "xv 1.png");
    assert_eq!(app.take_resize(), None, "the window stays put");
    key(&mut app, Window::Image, Key::Char('b'));
    assert_eq!(resized(&mut app), (30, 50));
}

#[test]
fn loading_from_another_folder_brings_that_folder() {
    let there = Fixture::new("there");
    let here = Fixture::new("here");
    let mut app = App::new(vec![here.files[2].clone()]);
    app.start();
    let (ctrl, alt) = (true, false);
    app.handle(
        Window::Image,
        Event::Key {
            key: Key::Char('l'),
            ctrl,
            alt,
        },
    );
    app.render(Window::Files, 350, 400);
    for c in there.files[1].to_str().unwrap().chars() {
        key(&mut app, Window::Files, Key::Char(c));
    }
    key(&mut app, Window::Files, Key::Enter);
    assert_eq!(app.title(Window::Image), "xv 1.png");
    // The neighbours are now the new folder's.
    std::fs::remove_dir_all(&here.dir).unwrap();
    key(&mut app, Window::Image, Key::Right);
    assert_eq!(app.title(Window::Image), "xv 2.png");
}

#[test]
fn changes_can_be_undone_and_redone_step_by_step() {
    let f = Fixture::new("undo");
    let mut app = f.app();
    let undo = |app: &mut App| chord(app, 'z', true, false);
    let redo = |app: &mut App| chord(app, 'y', true, false);
    key(&mut app, Window::Image, Key::Char('t'));
    assert_eq!(resized(&mut app), (30, 40));
    window_is(&mut app, 30, 40);
    drag(&mut app, (0, 0), (9, 19));
    key(&mut app, Window::Image, Key::Char('c'));
    assert_eq!(resized(&mut app), (10, 20));
    undo(&mut app);
    assert_eq!(resized(&mut app), (30, 40));
    undo(&mut app);
    assert_eq!(resized(&mut app), (40, 30));
    undo(&mut app);
    assert_eq!(app.take_resize(), None, "nothing left");
    redo(&mut app);
    redo(&mut app);
    assert_eq!(resized(&mut app), (10, 20));
}

#[test]
fn ctrl_delete_trashes_at_once_and_moves_on() {
    let f = Fixture::new("trash");
    let mut app = f.app();
    app.set_remover(|p| std::fs::rename(p, p.with_extension("gone")).map_err(|e| e.to_string()));
    let (ctrl, alt) = (true, false);
    app.handle(
        Window::Image,
        Event::Key {
            key: Key::Delete,
            ctrl,
            alt,
        },
    );
    assert!(!f.files[0].exists() && f.files[0].with_extension("gone").exists());
    assert_eq!(app.title(Window::Image), "xv 1.png");
}

#[test]
fn animations_play_until_stepped_by_hand() {
    let f = Fixture::new("pages");
    // A two-frame 2x1 GIF: black, then white.
    let frame = |index: u8| {
        let code = [0x44 | index << 3, 0x01];
        let mut v = vec![0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2];
        v.extend(code);
        v.push(0);
        v
    };
    let mut gif = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff".to_vec();
    gif.extend(frame(0));
    gif.extend(frame(1));
    gif.push(0x3b);
    let path = f.dir.join("two.gif");
    std::fs::write(&path, gif).unwrap();
    let mut app = App::new(vec![path]);
    app.start();
    let start = std::time::Instant::now();
    let mut seen = 0;
    while seen < 3 {
        seen += u32::from(app.tick());
        assert!(start.elapsed().as_secs() < 5, "stuck after {seen} frames");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(app.animating() && app.busy());
    key(&mut app, Window::Image, Key::PageDown);
    assert!(!app.animating() && !app.busy());
}
