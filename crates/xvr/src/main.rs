//! `xvr`: the native Wayland shell around `xv-ui`.
//!
//! It owns the windows, turns compositor events into UI events and copies the
//! UI's pixel buffers to the screen. All behaviour lives in `xv-ui`.

mod gpu;
mod guard;

use std::collections::HashMap;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use clap::Parser;
use guard::{near, SizeGuard};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, OwnedDisplayHandle};
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{Fullscreen, Window as WinitWindow, WindowId};
use xv_ui::{App, Button, Event, Key, Window};

/// An image viewer in the style of John Bradley's XV. Wayland only.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Slideshow: move to the next file after this many seconds.
    #[arg(long, value_name = "SECONDS", value_parser = clap::value_parser!(u32).range(1..=3600))]
    wait: Option<u32>,

    /// With --wait, start again after the last file.
    #[arg(long, requires = "wait")]
    wrap: bool,

    /// Show the files in a random order.
    #[arg(long)]
    random: bool,

    /// Images to view. A directory stands for the files inside it.
    files: Vec<PathBuf>,

    /// Pixel size of the interface, 1 to 4. The default follows the display.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=4))]
    scale: Option<u32>,

    /// Draw with the CPU even if there is a GPU.
    #[arg(long)]
    no_gpu: bool,
}

fn expand(args: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for path in args {
        if path.is_dir() {
            let mut inside: Vec<PathBuf> = std::fs::read_dir(&path)
                .into_iter()
                .flatten()
                .filter_map(|e| Some(e.ok()?.path()))
                .filter(|p| p.is_file())
                .collect();
            inside.retain(|p| xv_core::supported_extension(p));
            inside
                .sort_by(|a, b| xv_core::natural_order(&a.to_string_lossy(), &b.to_string_lossy()));
            out.extend(inside);
        } else {
            out.push(path);
        }
    }
    out
}

/// Each kind of window has its own id, because desktops that remember window
/// geometry do so per id.
fn app_id(which: Window) -> &'static str {
    match which {
        Window::Image => "xvrust",
        Window::Controls => "xvrust-controls",
        Window::Files => "xvrust-files",
        Window::Info => "xvrust-info",
        Window::Browser => "xvrust-schnauzer",
        Window::Tool => "xvrust-tool",
    }
}

/// How a window's pixels reach the screen.
enum Painter {
    Cpu(softbuffer::Surface<OwnedDisplayHandle, Arc<WinitWindow>>),
    Gpu(gpu::Screen),
}

struct Surface {
    window: Arc<WinitWindow>,
    painter: Painter,
    title: String,
    pointer: (i32, i32),
    wheel: f64,
    /// Until then the image window refuses sizes other than its own.
    insist_until: Instant,
    fullscreen: bool,
}

struct Shell {
    app: App,
    context: softbuffer::Context<OwnedDisplayHandle>,
    surfaces: HashMap<Window, Surface>,
    display: OwnedDisplayHandle,
    /// Draws the image window, when there is one to use.
    gpu: Option<gpu::Gpu>,
    /// Not wanted, or it failed.
    no_gpu: bool,
    modifiers: ModifiersState,
    started: bool,
    /// The `--scale` option.
    scale: Option<u32>,
    /// The image window's size once a command or the user has set one.
    held: Option<PhysicalSize<u32>>,
    /// Tells a border drag from the desktop pushing a remembered size.
    guard: SizeGuard,
    error: Option<anyhow::Error>,
}

impl Shell {
    /// Device pixels per UI pixel. Always a whole number, because xv's bitmap
    /// fonts turn to mush when stretched by a fraction. A picture is shown at
    /// one image pixel per device pixel.
    fn pixel_scale(&self, which: Window, display_scale: f64) -> u32 {
        if which == Window::Image && self.app.has_picture() {
            1
        } else {
            self.ui_scale(display_scale)
        }
    }

    fn ui_scale(&self, display_scale: f64) -> u32 {
        self.scale
            .unwrap_or_else(|| (display_scale.round() as u32).clamp(1, 4))
    }

    /// The size in device pixels that a window wants to be.
    fn wanted_size(&self, which: Window, display_scale: f64) -> PhysicalSize<u32> {
        let k = self.ui_scale(display_scale);
        match which {
            // One size, whatever is loaded into it.
            Window::Image => self.held.unwrap_or_else(|| {
                let (w, h) = App::START_SIZE;
                PhysicalSize::new(w * k, h * k)
            }),
            other => {
                let (w, h) = self.app.geometry(other).0;
                PhysicalSize::new(w * k, h * k)
            }
        }
    }

    /// Handle the image window being given a size. Returns false if refused.
    fn accept_size(&mut self, size: PhysicalSize<u32>) -> bool {
        let Some(s) = self.surfaces.get(&Window::Image) else {
            return true;
        };
        let window = s.window.clone();
        if window.is_maximized() || window.fullscreen().is_some() {
            return true;
        }
        let wanted = self.wanted_size(Window::Image, window.scale_factor());
        let now = Instant::now();
        let insisting = now < s.insist_until;
        if !self.guard.accept(size, wanted, insisting, now) {
            let _ = window.request_inner_size(wanted);
            return false;
        }
        if !near(size, wanted) {
            // The user resized it.
            self.held = Some(size);
        }
        true
    }

    /// Give the image window the size the application asked for.
    fn resize_image(&mut self, size: PhysicalSize<u32>) {
        let Some(s) = self.surfaces.get(&Window::Image) else {
            return;
        };
        let window = s.window.clone();
        // A maximised window keeps its size; the picture is fitted into it.
        if window.is_maximized() || window.fullscreen().is_some() {
            let actual = window.inner_size();
            self.tell_size(actual);
            return;
        }
        let old = self.wanted_size(Window::Image, window.scale_factor());
        self.guard.moved(old, size);
        self.held = Some(size);
        // A `Some` answer means the size changed at once, with no event.
        let _ = window.request_inner_size(size);
        self.tell_size(size);
    }

    fn tell_size(&mut self, size: PhysicalSize<u32>) {
        let (w, h) = (size.width, size.height);
        self.app.handle(Window::Image, Event::Resize { w, h });
    }

    /// A GPU surface for the image window, if the GPU is to be used.
    fn gpu_screen(&mut self, window: &Arc<WinitWindow>) -> Option<gpu::Screen> {
        if self.no_gpu {
            return None;
        }
        if let Some(gpu) = &self.gpu {
            return gpu.screen(window);
        }
        let Some((gpu, screen)) = gpu::Gpu::new(self.display.clone(), window) else {
            self.no_gpu = true;
            return None;
        };
        self.app.use_gpu(Some((gpu.largest_texture(), gpu.name())));
        self.gpu = Some(gpu);
        Some(screen)
    }

    fn create(&mut self, el: &ActiveEventLoop, which: Window) -> Result<Surface> {
        let (_, (min_w, min_h)) = self.app.geometry(which);
        // A first guess; corrected below once the window knows its scale.
        let guess = el
            .primary_monitor()
            .or_else(|| el.available_monitors().next())
            .map_or(1.0, |m| m.scale_factor());
        let title = self.app.title(which);
        let attributes = WinitWindow::default_attributes()
            .with_title(&title)
            .with_name(app_id(which), "xvrust")
            .with_inner_size(self.wanted_size(which, guess))
            // The window does not know its scale yet, so give the minimum in
            // logical units, low enough for any scale. Too high a minimum makes
            // the compositor override the size asked for.
            .with_min_inner_size(LogicalSize::new(min_w * 3 / 4, min_h * 3 / 4));
        let window = Arc::new(el.create_window(attributes)?);
        let scale = window.scale_factor();
        let _ = window.request_inner_size(self.wanted_size(which, scale));
        let screen = (which == Window::Image)
            .then(|| self.gpu_screen(&window))
            .flatten();
        let painter = match screen {
            Some(screen) => Painter::Gpu(screen),
            None => Painter::Cpu(
                softbuffer::Surface::new(&self.context, window.clone())
                    .map_err(|e| anyhow::anyhow!("cannot create a surface: {e}"))?,
            ),
        };
        Ok(Surface {
            window,
            painter,
            title,
            pointer: (0, 0),
            wheel: 0.0,
            fullscreen: false,
            insist_until: Instant::now() + Duration::from_millis(700),
        })
    }

    /// Make the real windows match what the application wants.
    fn sync(&mut self, el: &ActiveEventLoop) {
        if self.app.quit_requested() {
            el.exit();
            return;
        }
        for which in Window::ALL {
            if !self.app.is_open(which) {
                self.surfaces.remove(&which);
            } else if !self.surfaces.contains_key(&which) {
                match self.create(el, which) {
                    Ok(s) => {
                        if which == Window::Image {
                            let size = self.wanted_size(which, s.window.scale_factor());
                            self.app.handle(
                                which,
                                Event::Resize {
                                    w: size.width,
                                    h: size.height,
                                },
                            );
                        }
                        self.surfaces.insert(which, s);
                    }
                    Err(e) => {
                        self.error = Some(e);
                        el.exit();
                        return;
                    }
                }
            }
        }
        let resized = self.app.take_resize();
        if let Some((w, h)) = resized {
            self.resize_image(PhysicalSize::new(w, h));
        }
        if let Some(s) = self.surfaces.get_mut(&Window::Image) {
            let want = self.app.fullscreen();
            if want != s.fullscreen {
                s.fullscreen = want;
                // Ignore odd sizes while the desktop changes things around.
                s.insist_until = Instant::now() + Duration::from_millis(700);
                s.window
                    .set_fullscreen(want.then_some(Fullscreen::Borderless(None)));
            }
        }
        for (which, s) in &mut self.surfaces {
            let title = self.app.title(*which);
            if title != s.title {
                s.window.set_title(&title);
                s.title = title;
            }
            s.window.request_redraw();
        }
        // A requested redraw waits for the desktop to ask for a frame, which
        // it may not do until the window has its new size. Draw at once.
        if resized.is_some() {
            if let Err(e) = self.redraw(Window::Image) {
                self.error = Some(e);
                el.exit();
            }
        }
    }

    fn redraw(&mut self, which: Window) -> Result<()> {
        let Some(s) = self.surfaces.get(&which) else {
            return Ok(());
        };
        let s_scale = s.window.scale_factor();
        let physical = s.window.inner_size();
        let (Some(pw), Some(ph)) = (
            NonZeroU32::new(physical.width),
            NonZeroU32::new(physical.height),
        ) else {
            return Ok(());
        };
        let k = self.pixel_scale(which, s_scale);
        self.app.set_ui_scale(self.ui_scale(s_scale));
        let canvas = self.app.render(
            which,
            physical.width.div_ceil(k),
            physical.height.div_ceil(k),
        );
        let Some(s) = self.surfaces.get_mut(&which) else {
            return Ok(());
        };
        let window = s.window.clone();
        match &mut s.painter {
            Painter::Cpu(surface) => {
                let failed = |e| anyhow::anyhow!("drawing failed: {e}");
                surface.resize(pw, ph).map_err(failed)?;
                let mut buffer = surface.buffer_mut().map_err(failed)?;
                canvas.present(k, pw.get() as usize, &mut buffer);
                window.pre_present_notify();
                buffer.present().map_err(failed)?;
            }
            Painter::Gpu(screen) => {
                let Some(gpu) = &mut self.gpu else {
                    return Ok(());
                };
                let (w, h) = (pw.get(), ph.get());
                let mut overlay = vec![0; w as usize * h as usize];
                canvas.present(k, w as usize, &mut overlay);
                let drawn = gpu.draw(screen, (w, h), &overlay, canvas.layer(), || {
                    window.pre_present_notify();
                });
                match drawn {
                    Ok(true) => {}
                    Ok(false) => window.request_redraw(),
                    Err(()) => self.drop_gpu(),
                }
            }
        }
        Ok(())
    }

    /// Carry on with the CPU. The window is made again, as a GPU surface
    /// cannot be handed back.
    fn drop_gpu(&mut self) {
        self.no_gpu = true;
        self.surfaces.remove(&Window::Image);
        self.gpu = None;
        self.app.use_gpu(None);
    }

    fn translate(&mut self, which: Window, event: WindowEvent) -> Option<Event> {
        let scale = self.surfaces.get(&which)?.window.scale_factor();
        let k = self.pixel_scale(which, scale);
        let s = self.surfaces.get_mut(&which)?;
        let (x, y) = s.pointer;
        match event {
            WindowEvent::CloseRequested => Some(Event::Close),
            WindowEvent::Resized(size) => {
                // The image window is measured in device pixels.
                let k = if which == Window::Image { 1 } else { k };
                Some(Event::Resize {
                    w: size.width.div_ceil(k),
                    h: size.height.div_ceil(k),
                })
            }
            WindowEvent::CursorMoved { position, .. } => {
                let PhysicalPosition { x, y } = position;
                let k = f64::from(k);
                s.pointer = ((x / k) as i32, (y / k) as i32);
                Some(Event::Move {
                    x: s.pointer.0,
                    y: s.pointer.1,
                })
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Middle => Button::Middle,
                    MouseButton::Right => Button::Right,
                    _ => return None,
                };
                Some(match state {
                    ElementState::Pressed => Event::Press { button, x, y },
                    ElementState::Released => Event::Release { button, x, y },
                })
            }
            // Over a picture the wheel zooms and a touchpad pans.
            WindowEvent::MouseWheel { delta, .. } if which == Window::Image => {
                let ctrl = self.modifiers.control_key();
                match delta {
                    MouseScrollDelta::LineDelta(_, dy) => Some(Event::Zoom {
                        x,
                        y,
                        amount: (dy * 120.0) as i32,
                    }),
                    MouseScrollDelta::PixelDelta(p) if ctrl => Some(Event::Zoom {
                        x,
                        y,
                        amount: (p.y * 4.0) as i32,
                    }),
                    MouseScrollDelta::PixelDelta(p) => Some(Event::Pan {
                        dx: p.x as i32,
                        dy: p.y as i32,
                    }),
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                s.wheel -= match delta {
                    MouseScrollDelta::LineDelta(_, dy) => f64::from(dy) * 3.0,
                    MouseScrollDelta::PixelDelta(p) => p.y / scale / 16.0,
                };
                let lines = s.wheel.trunc();
                s.wheel -= lines;
                (lines != 0.0).then_some(Event::Wheel {
                    x,
                    y,
                    lines: lines as i32,
                })
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
                None
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed {
                    return None;
                }
                Some(Event::Key {
                    key: key(&event.logical_key)?,
                    ctrl: self.modifiers.control_key(),
                    alt: self.modifiers.alt_key(),
                })
            }
            _ => None,
        }
    }
}

fn key(k: &WinitKey) -> Option<Key> {
    Some(match k {
        WinitKey::Character(s) => Key::Char(s.chars().next()?),
        WinitKey::Named(n) => match n {
            NamedKey::Space => Key::Char(' '),
            NamedKey::F11 => Key::Char('f'),
            NamedKey::Enter => Key::Enter,
            NamedKey::Escape => Key::Escape,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::Tab => Key::Tab,
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            _ => return None,
        },
        _ => return None,
    })
}

impl ApplicationHandler for Shell {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if !self.started {
            self.started = true;
            let monitor = el
                .primary_monitor()
                .or_else(|| el.available_monitors().next());
            if let Some(m) = monitor {
                let size = m.size();
                self.app.set_screen_size(size.width, size.height);
            }
            self.app.start();
        }
        self.sync(el);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(which) = self
            .surfaces
            .iter()
            .find_map(|(w, s)| (s.window.id() == id).then_some(*w))
        else {
            return;
        };
        match event {
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.redraw(which) {
                    self.error = Some(e);
                    el.exit();
                } else if !self.surfaces.contains_key(&which) {
                    self.sync(el);
                }
            }
            WindowEvent::ScaleFactorChanged {
                scale_factor,
                mut inner_size_writer,
            } => {
                let size = self.wanted_size(which, scale_factor);
                let _ = inner_size_writer.request_inner_size(size);
                self.sync(el);
            }
            other => {
                if let WindowEvent::Resized(size) = other {
                    if which == Window::Image && !self.accept_size(size) {
                        // Show the size we are keeping; see `sync`.
                        if let Err(e) = self.redraw(which) {
                            self.error = Some(e);
                            el.exit();
                        }
                        return;
                    }
                }
                if let Some(event) = self.translate(which, other) {
                    if self.app.handle(which, event) {
                        self.sync(el);
                    }
                }
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.app.tick() {
            self.sync(el);
        }
        el.set_control_flow(if self.app.busy() {
            ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(10))
        } else {
            ControlFlow::Wait
        });
    }
}

/// Fisher-Yates with a generator seeded from the clock.
fn shuffle(files: &mut [PathBuf]) {
    let mut seed = std::time::UNIX_EPOCH
        .elapsed()
        .map_or(1, |d| d.as_nanos() as u64)
        | 1;
    for i in (1..files.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        files.swap(i, (seed % (i as u64 + 1)) as usize);
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    let event_loop = EventLoop::new()
        .context("cannot connect to a Wayland compositor (xvr does not run on plain X11)")?;
    let context = softbuffer::Context::new(event_loop.owned_display_handle())
        .map_err(|e| anyhow::anyhow!("cannot set up drawing: {e}"))?;
    let mut files = expand(args.files);
    if args.random {
        shuffle(&mut files);
    }
    let mut app = App::new(files);
    app.background_loading();
    if let Some(seconds) = args.wait {
        app.slideshow(Duration::from_secs(seconds.into()), args.wrap);
    }
    let mut shell = Shell {
        app,
        context,
        surfaces: HashMap::new(),
        display: event_loop.owned_display_handle(),
        gpu: None,
        no_gpu: args.no_gpu,
        modifiers: ModifiersState::empty(),
        started: false,
        scale: args.scale,
        held: None,
        guard: SizeGuard::default(),
        error: None,
    };
    event_loop.run_app(&mut shell)?;
    shell.error.map_or(Ok(()), Err)
}
