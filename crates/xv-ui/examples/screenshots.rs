//! Render every window to PNG files without a display:
//! `cargo run -p xv-ui --example screenshots -- OUTDIR IMAGE...`

use std::path::PathBuf;

use xv_ui::{App, Button, Event, Key, Window};

fn main() {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let out = args.next().expect("usage: screenshots OUTDIR IMAGE...");
    std::fs::create_dir_all(&out).expect("create output directory");
    let mut app = App::new(args.collect());
    app.start();

    let shot = |app: &mut App, w: Window, name: &str| {
        let ((width, height), _) = app.geometry(w);
        app.handle(
            w,
            Event::Resize {
                w: width,
                h: height,
            },
        );
        let image = app.render(w, width, height).to_image();
        let path = out.join(format!("{name}.png"));
        xv_core::save(&image, &path, xv_core::SaveFormat::Png, false).expect("write screenshot");
    };
    let key = |app: &mut App, c, ctrl| {
        app.handle(
            Window::Image,
            Event::Key {
                key: Key::Char(c),
                ctrl,
                alt: false,
            },
        );
    };

    shot(&mut app, Window::Image, "image");
    key(&mut app, '?', false);
    shot(&mut app, Window::Controls, "controls");
    // Open the "Image Size" menu.
    app.handle(
        Window::Controls,
        Event::Press {
            button: Button::Left,
            x: 380,
            y: 35,
        },
    );
    shot(&mut app, Window::Controls, "menu");
    key(&mut app, 'l', true);
    shot(&mut app, Window::Files, "load");
    key(&mut app, 'i', false);
    shot(&mut app, Window::Info, "info");
    key(&mut app, 'v', true);
    while app.busy() {
        app.tick();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    shot(&mut app, Window::Browser, "browser");

    for (ch, ctrl, name) in [
        ('e', false, "colors"),
        ('P', false, "pad"),
        ('t', true, "hex"),
        ('g', true, "grab"),
    ] {
        key(&mut app, ch, ctrl);
        if name == "hex" {
            // The viewer's second button switches to hex.
            shot(&mut app, Window::Tool, "text");
            app.handle(
                Window::Tool,
                Event::Press {
                    button: Button::Left,
                    x: 136,
                    y: 360,
                },
            );
        }
        shot(&mut app, Window::Tool, name);
    }
    key(&mut app, 'l', true);
    key(&mut app, 's', true);
    app.handle(
        Window::Files,
        Event::Press {
            button: Button::Left,
            x: 200,
            y: 12,
        },
    );
    shot(&mut app, Window::Files, "formats");
}
