//! Application state and the commands that act on it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use xv_core::ops::{self, Adjust, Algorithm};
use xv_core::{Image, Rect};

use crate::browser::Browser;
use crate::canvas::{Canvas, BG, FG, FONT};
use crate::controls::Controls;
use crate::files::Files;
use crate::loader::{Loader, Outcome};
use crate::player::Player;
use crate::sidebar::Sidebar;
use crate::system::Grab;
use crate::thumbs::Thumbs;
use crate::tools::{Form, Tool};
use crate::view::View;
use crate::widgets::{self, Face};
use crate::{canvas::Area, Button, Event, Key, Window};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Display {
    Raw,
    Dithered,
    #[default]
    Smooth,
}

/// Everything a button, menu item or key can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Next,
    Prev,
    Load,
    Save,
    Delete,
    DeleteEntry,
    DeleteFile,
    Quit,
    Crop,
    Uncrop,
    AutoCrop,
    RotateCw,
    RotateCcw,
    FlipH,
    FlipV,
    Normal,
    Max,
    Maxpect,
    Double,
    Half,
    Grow,
    Shrink,
    ReAspect,
    FourByThree,
    IntExpand,
    Show(Display),
    Mode8(bool),
    LockMode,
    UndoAll,
    Undo,
    Redo,
    /// Move the current file to the trash without asking.
    Trash,
    Alg(Algorithm),
    /// Reduce to 8 bits for good: quickly by dithering, or by median cut.
    Reduce {
        quick: bool,
    },
    Blend,
    Copy,
    Cut,
    Paste,
    Clear,
    CopyRotate,
    ClearRotate,
    ColorEditor,
    Comments,
    TextView,
    SetSize,
    Pad,
    Annotate,
    Grab,
    AskPrint,
    Print,
    NextPage,
    PrevPage,
    /// Zoom by a factor of the given percentage about the window's centre.
    Zoom(u32),
    /// Fit the window again.
    Fit,
    /// One picture pixel to one screen pixel.
    ActualSize,
    Fullscreen,
    /// Stop the window following the size of each picture.
    KeepSize,
    Sidebar,
    ToggleControls,
    Info,
    Browser,
    About,
    KeyHelp,
}

/// A modal question or notice shown over one window.
pub(crate) struct Popup {
    pub window: Window,
    pub lines: Vec<String>,
    pub buttons: Vec<(&'static str, Option<PopupAction>)>,
}

#[derive(Clone, Debug)]
pub(crate) enum PopupAction {
    Cmd(Cmd),
    Overwrite(PathBuf),
}

#[derive(Default)]
pub(crate) struct Meta {
    pub format: &'static str,
    pub greyscale: bool,
    pub file_size: u64,
    pub width: u32,
    pub height: u32,
    pub page: u32,
    pub pages: u32,
    /// What the camera recorded, for photographs.
    pub details: Vec<(&'static str, String)>,
}

type Remove = fn(&Path) -> Result<(), String>;

/// A rectangle in window coordinates, possibly larger than the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

/// The loaded picture and the copies needed to undo edits.
pub(crate) struct Picture {
    pub image: Arc<Image>,
    before_algorithms: Option<Arc<Image>>,
    before_crop: Option<Arc<Image>>,
    pub meta: Meta,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
}

/// The picture as it was before a change.
struct Snapshot {
    image: Arc<Image>,
    before_algorithms: Option<Arc<Image>>,
    before_crop: Option<Arc<Image>>,
}

/// Memory the undo steps may hold, and the most there can be of them.
const UNDO_BYTES: usize = 512 << 20;
const UNDO_STEPS: usize = 50;

impl Picture {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            image: self.image.clone(),
            before_algorithms: self.before_algorithms.clone(),
            before_crop: self.before_crop.clone(),
        }
    }

    fn restore(&mut self, s: Snapshot) {
        self.image = s.image;
        self.before_algorithms = s.before_algorithms;
        self.before_crop = s.before_crop;
    }

    /// Call before changing anything, so the change can be undone.
    fn remember(&mut self) {
        self.redo.clear();
        let now = self.snapshot();
        self.undo.push(now);
        let mut used = 0;
        let keep = self
            .undo
            .iter()
            .rev()
            .take(UNDO_STEPS)
            .take_while(|s| {
                used += s.image.pixels().len() * 3;
                used <= UNDO_BYTES
            })
            .count();
        // The last step is always kept, however large the picture.
        let extra = self.undo.len() - keep.max(1);
        self.undo.drain(..extra);
    }
}

/// Size of the picture shown when no file is loaded.
const STARTUP_SIZE: (u32, u32) = (480, 270);

/// Largest picture the image window will be scaled up to.
const MAX_VIEW_PIXELS: u64 = 40_000_000;

pub struct App {
    pub(crate) files: Vec<PathBuf>,
    pub(crate) current: Option<usize>,
    pub(crate) picture: Option<Picture>,
    pub(crate) display: Display,
    pub(crate) mode8: bool,
    pub(crate) lock_mode: bool,
    /// Size of the image window, in device pixels. Loading never changes it.
    pub(crate) view_size: (u32, u32),
    /// Stretch the picture to the window (after a size command), rather than
    /// fit it inside with its own proportions.
    pub(crate) fill: bool,
    /// Bumped whenever the pixels change, to invalidate cached renderings.
    pub(crate) generation: u64,
    pub(crate) screen: (u32, u32),
    /// The two message lines at the foot of the controls window.
    pub(crate) status: [String; 2],
    pub(crate) controls: Controls,
    pub(crate) dialog: Files,
    pub(crate) view: View,
    pub(crate) browser: Browser,
    pub(crate) popup: Option<Popup>,
    open: HashSet<Window>,
    resize: Option<(u32, u32)>,
    quit: bool,
    /// Colour editor settings, applied to what is shown and saved.
    pub(crate) adjust: Adjust,
    clipboard: Option<Image>,
    pub(crate) form: Form,
    pub(crate) grab: Option<Grab>,
    slides: Option<Slides>,
    fullscreen: bool,
    pub(crate) keep_size: bool,
    pub(crate) ui_scale: u32,
    /// Absent in tests and tools, where loading is immediate.
    loader: Option<Loader>,
    player: Option<Player>,
    /// The largest picture the shell's GPU takes, if it is drawing.
    pub(crate) gpu: Option<u32>,
    pub(crate) renderer: String,
    pub(crate) thumbs: Thumbs,
    pub(crate) sidebar: Sidebar,
    /// The file list is one folder, gathered for browsing.
    folder_list: bool,
    /// How files are got rid of; replaced in tests.
    remove: Remove,
    /// The file being waited for.
    pending: Option<Pending>,
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    index: usize,
    since: Instant,
    /// Whether the wait has been long enough to be worth mentioning.
    announced: bool,
    /// Which way to carry on if the file turns out to be unreadable.
    forward: Option<bool>,
}

struct Slides {
    every: Duration,
    wrap: bool,
    next: Instant,
}

pub(crate) fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(
        || p.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

impl App {
    pub fn new(files: Vec<PathBuf>) -> Self {
        Self {
            files,
            current: None,
            picture: None,
            display: Display::default(),
            mode8: false,
            lock_mode: false,
            view_size: STARTUP_SIZE,
            fill: false,
            generation: 0,
            screen: (1280, 800),
            status: Default::default(),
            controls: Controls::default(),
            dialog: Files::default(),
            view: View::default(),
            browser: Browser::default(),
            popup: None,
            open: HashSet::from([Window::Image]),
            resize: None,
            quit: false,
            adjust: Adjust::default(),
            clipboard: None,
            form: Form::default(),
            grab: None,
            slides: None,
            fullscreen: false,
            keep_size: false,
            ui_scale: 1,
            loader: None,
            player: None,
            gpu: None,
            renderer: "CPU".into(),
            thumbs: Thumbs::default(),
            sidebar: Sidebar::default(),
            folder_list: false,
            remove: |path| trash::delete(path).map_err(|e| e.to_string()),
            pending: None,
        }
    }

    /// Load the first file that opens. Call once the screen size is known.
    pub fn start(&mut self) {
        let named = self.files.first().cloned();
        let single = self.files.len() == 1;
        self.gather_folder();
        let first = named
            .filter(|_| single)
            .and_then(|n| self.files.iter().position(|f| *f == n))
            .unwrap_or(0);
        for i in (first..self.files.len()).chain(0..first) {
            if self.select(i) {
                return;
            }
        }
        // Say why nothing opened.
        if !self.files.is_empty() {
            self.show(Window::Controls);
        }
    }

    /// Step through the files on a timer.
    pub fn slideshow(&mut self, every: Duration, wrap: bool) {
        self.slides = Some(Slides {
            every,
            wrap,
            next: Instant::now() + every,
        });
    }

    pub fn set_screen_size(&mut self, w: u32, h: u32) {
        self.screen = (w.max(100), h.max(100));
    }

    pub fn has_picture(&self) -> bool {
        self.picture.is_some()
    }

    /// The size of the image window before anything changes it, in UI pixels.
    pub const START_SIZE: (u32, u32) = STARTUP_SIZE;

    /// Where the whole picture goes in an image window of size `w` by `h`.
    /// When zoomed in, parts of it lie outside the window.
    pub(crate) fn placement(&self, w: u32, h: u32) -> Place {
        let side = self.sidebar_width().min(w.saturating_sub(1));
        let area = self.place_in(w - side, h);
        Place {
            x: area.x + i64::from(side),
            ..area
        }
    }

    /// The same, for a picture area of size `w` by `h`.
    fn place_in(&self, w: u32, h: u32) -> Place {
        let (ww, wh) = (i64::from(w), i64::from(h));
        let full = Place {
            x: 0,
            y: 0,
            w: ww,
            h: wh,
        };
        let Some(p) = &self.picture else { return full };
        let (iw, ih) = (i64::from(p.image.width()), i64::from(p.image.height()));
        if let Some(z) = self.view.zoom {
            let size = |v: i64| ((v as f64 * z.scale).round() as i64).max(1);
            let (pw, ph) = (size(iw), size(ih));
            // Centre what fits; otherwise never leave a gap at an edge.
            let start = |centre: f64, shown: i64, window: i64| {
                if shown <= window {
                    (window - shown) / 2
                } else {
                    let want = (window as f64 / 2.0 - centre * z.scale).round() as i64;
                    want.clamp(window - shown, 0)
                }
            };
            return Place {
                x: start(z.cx, pw, ww),
                y: start(z.cy, ph, wh),
                w: pw,
                h: ph,
            };
        }
        if self.fill {
            return full;
        }
        // Shrink what does not fit; never enlarge.
        let (pw, ph) = if iw <= ww && ih <= wh {
            (iw, ih)
        } else if iw * wh > ih * ww {
            (ww, (ih * ww / iw).max(1))
        } else {
            ((iw * wh / ih).max(1), wh)
        };
        // Window sizes pass through logical units and can come back a pixel
        // or two out, which must not show as a thin border.
        if (0..=2).contains(&(ww - pw)) && (0..=2).contains(&(wh - ph)) {
            return full;
        }
        Place {
            x: (ww - pw) / 2,
            y: (wh - ph) / 2,
            w: pw,
            h: ph,
        }
    }

    pub fn fullscreen(&self) -> bool {
        self.fullscreen
    }

    /// Device pixels per interface pixel, for anything drawn over a picture.
    pub fn set_ui_scale(&mut self, k: u32) {
        self.ui_scale = k.clamp(1, 4);
    }

    /// With a single file named, step through everything beside it, as modern
    /// viewers do.
    fn gather_folder(&mut self) {
        let [only] = self.files.as_slice() else {
            return;
        };
        if !only.is_file() {
            return;
        }
        let only = only.clone();
        let folder = match only.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let Ok(entries) = std::fs::read_dir(&folder) else {
            return;
        };
        let mut names: Vec<String> = entries
            .filter_map(Result::ok)
            .filter(|e| e.path().is_file())
            .map(|e| e.file_name())
            .filter_map(|n| n.into_string().ok())
            .filter(|n| !n.starts_with('.') && xv_core::supported_extension(Path::new(n)))
            .collect();
        names.sort_by(|a, b| xv_core::natural_order(a, b));
        let mine = only.file_name();
        if !names.iter().any(|n| Some(n.as_ref()) == mine) {
            return;
        }
        self.folder_list = true;
        self.files = names
            .iter()
            .map(|n| {
                if Some(n.as_ref()) == mine {
                    only.clone()
                } else {
                    only.with_file_name(n)
                }
            })
            .collect();
    }

    pub fn is_open(&self, w: Window) -> bool {
        self.open.contains(&w)
    }

    pub fn quit_requested(&self) -> bool {
        self.quit
    }

    /// A new size the image window should take, if one is pending.
    pub fn take_resize(&mut self) -> Option<(u32, u32)> {
        self.resize.take()
    }

    /// Size a window should be created with, and its minimum size.
    pub fn geometry(&self, w: Window) -> ((u32, u32), (u32, u32)) {
        match w {
            Window::Image => (STARTUP_SIZE, (1, 1)),
            Window::Controls => ((440, 348), (440, 332)),
            Window::Files => ((350, 400), (330, 300)),
            Window::Info => ((500, 384), (500, 384)),
            Window::Browser => ((640, 480), (340, 240)),
            Window::Tool => ((480, 380), (360, 300)),
        }
    }

    pub fn title(&self, w: Window) -> String {
        match w {
            Window::Image => match (self.current, &self.picture) {
                (Some(i), p) => {
                    let name = file_name(&self.files[i]);
                    match p.as_ref().map(|p| &p.meta) {
                        Some(m) if m.pages > 1 && !self.animating() => {
                            format!("xv {name} (page {} of {})", m.page + 1, m.pages)
                        }
                        _ => format!("xv {name}"),
                    }
                }
                (None, Some(p)) => format!("xv {}", p.meta.format),
                (None, None) => "xv".into(),
            },
            Window::Controls => "xv controls".into(),
            Window::Files if self.dialog.saving => "xv save".into(),
            Window::Files => "xv load".into(),
            Window::Info => "xv info".into(),
            Window::Browser => "xv visual schnauzer".into(),
            Window::Tool => self.form.tool.map_or("xv", Tool::title).into(),
        }
    }

    /// Collect background results. Returns true if a redraw is needed.
    pub fn tick(&mut self) -> bool {
        let found = self.thumbs.collect();
        let grabbed = self.run_grab();
        let slid = self.next_slide();
        let loaded = self.collect_load();
        let moved = self.next_frame();
        found || grabbed || slid || loaded || moved
    }

    fn next_frame(&mut self) -> bool {
        let (Some(player), Some(picture)) = (self.player.take(), &mut self.picture) else {
            return false;
        };
        let (player, frame) = player.tick(&mut picture.image);
        self.player = player;
        match frame {
            Some(n) => {
                picture.meta.page = n as u32;
                true
            }
            None => false,
        }
    }

    fn next_slide(&mut self) -> bool {
        let Some(s) = &mut self.slides else {
            return false;
        };
        if Instant::now() < s.next {
            return false;
        }
        s.next = Instant::now() + s.every;
        let wrap = s.wrap;
        let last = self.current.is_none_or(|i| i + 1 >= self.files.len());
        if !last {
            self.step(true);
        } else if wrap {
            self.current = None;
            self.step(true);
        } else {
            self.slides = None;
        }
        true
    }

    /// Whether [`App::tick`] still has work to wait for.
    pub fn busy(&self) -> bool {
        self.thumbs.busy()
            || self.pending.is_some()
            || self.grab.is_some()
            || self.slides.is_some()
            || self.player.is_some()
    }

    pub fn render(&mut self, window: Window, w: u32, h: u32) -> Canvas {
        let mut c = Canvas::new(w, h);
        match window {
            Window::Image => self.draw_view(&mut c),
            Window::Controls => self.draw_controls(&mut c),
            Window::Files => self.draw_files(&mut c),
            Window::Info => self.draw_info(&mut c),
            Window::Browser => self.draw_browser(&mut c),
            Window::Tool => self.draw_tool(&mut c),
        }
        if self.popup.as_ref().is_some_and(|p| p.window == window) {
            self.draw_popup(&mut c);
        }
        c
    }

    /// Deliver an event. Returns true if anything may need redrawing.
    pub fn handle(&mut self, window: Window, event: Event) -> bool {
        if event == Event::Close {
            self.hide(window);
            // The program lasts as long as it has a picture or its controls.
            if !self.is_open(Window::Image) && !self.is_open(Window::Controls) {
                self.slides = None;
                self.quit = true;
            }
            return true;
        }
        if let Some(p) = &self.popup {
            if p.window == window && !matches!(event, Event::Resize { .. }) {
                return self.popup_event(event);
            }
        }
        match window {
            Window::Image => self.view_event(event),
            Window::Controls => self.controls_event(event),
            Window::Files => self.files_event(event),
            Window::Info => self.info_event(event),
            Window::Browser => self.browser_event(event),
            Window::Tool => self.tool_event(event),
        }
    }

    pub(crate) fn show(&mut self, w: Window) {
        self.open.insert(w);
    }

    pub(crate) fn hide(&mut self, w: Window) {
        self.open.remove(&w);
        if w == Window::Image {
            self.fullscreen = false;
        }
        if self.popup.as_ref().is_some_and(|p| p.window == w) {
            self.popup = None;
        }
    }

    pub(crate) fn say(&mut self, msg: impl Into<String>) {
        self.status = [msg.into(), String::new()];
    }

    /// Replace how files are removed, so tests need not fill the real trash.
    pub fn set_remover(&mut self, remove: fn(&Path) -> Result<(), String>) {
        self.remove = remove;
    }

    /// Leave scaling the picture to a GPU that takes textures up to the given
    /// size, described by `name`; `None` draws with the CPU.
    pub fn use_gpu(&mut self, gpu: Option<(u32, String)>) {
        let (largest, name) = gpu.map_or((None, "CPU".into()), |(l, n)| (Some(l), n));
        self.gpu = largest;
        self.renderer = name;
    }

    /// Decode on background threads and read neighbouring files ahead.
    pub fn background_loading(&mut self) {
        self.loader = Some(Loader::new());
    }

    /// The name of the file being decoded, if the user is waiting for one.
    pub(crate) fn loading(&self) -> Option<String> {
        let p = self.pending.filter(|p| p.announced)?;
        self.files.get(p.index).map(|f| file_name(f))
    }

    /// Make file `i` of the list current and display it. With background
    /// loading this may only start the work; `false` means it cannot be shown.
    pub(crate) fn select(&mut self, i: usize) -> bool {
        self.go_to(i, None)
    }

    fn go_to(&mut self, i: usize, forward: Option<bool>) -> bool {
        let Some(path) = self.files.get(i).cloned() else {
            return false;
        };
        self.pending = None;
        let Some(loader) = &self.loader else {
            let outcome = xv_core::load(&path)
                .map(Arc::new)
                .map_err(|e| e.to_string());
            return self.arrive(i, outcome);
        };
        // The wanted file first, then what is likely to be wanted next.
        let ahead: [isize; 6] = if forward == Some(false) {
            [0, -1, -2, -3, -4, 1]
        } else {
            [0, 1, 2, 3, 4, -1]
        };
        loader.want(
            ahead
                .iter()
                .filter_map(|&by| self.files.get(i.checked_add_signed(by)?).cloned()),
        );
        match loader.get(&path) {
            Some(outcome) => self.arrive(i, outcome),
            None => {
                self.pending = Some(Pending {
                    index: i,
                    since: Instant::now(),
                    announced: false,
                    forward,
                });
                self.controls.reveal(i);
                self.say(format!("Loading {}...", file_name(&path)));
                true
            }
        }
    }

    /// Show what was decoded for file `i`, or say why not.
    fn arrive(&mut self, i: usize, outcome: Outcome) -> bool {
        let loaded = match outcome {
            Ok(l) => l,
            Err(e) => {
                self.say(format!(
                    "Couldn't load '{}': {e}",
                    file_name(&self.files[i])
                ));
                return false;
            }
        };
        self.current = Some(i);
        self.controls.reveal(i);
        // Replaced below if this one moves too.
        self.player = None;
        if !self.lock_mode {
            self.mode8 = false;
            self.adjust = Adjust::default();
        }
        self.present(&loaded);
        if let Some(picture) = &mut self.picture {
            picture.meta.details = xv_core::photo_details(&self.files[i]);
        }
        if matches!(loaded.format, "GIF" | "PNG" | "WebP") {
            let path = self.files[i].clone();
            self.player = Some(Player::open(path, loaded.image.clone()));
        }
        true
    }

    /// Show the awaited file once it is ready.
    fn collect_load(&mut self) -> bool {
        let Some(p) = self.pending else {
            return false;
        };
        let Some(path) = self.files.get(p.index) else {
            self.pending = None;
            return false;
        };
        let Some(outcome) = self.loader.as_ref().and_then(|l| l.get(path)) else {
            if !p.announced && p.since.elapsed() > Duration::from_millis(200) {
                self.pending = Some(Pending {
                    announced: true,
                    ..p
                });
                return true;
            }
            return false;
        };
        self.pending = None;
        if !self.arrive(p.index, outcome) {
            if let Some(forward) = p.forward {
                self.step_from(p.index, forward);
            } else if self.picture.is_none() {
                self.step_from(p.index, true);
            }
        }
        true
    }

    fn present(&mut self, loaded: &xv_core::Loaded) {
        let (w, h) = (loaded.image.width(), loaded.image.height());
        self.say(format!(
            "{} {w}x{h} ({} bytes)",
            loaded.format, loaded.file_size
        ));
        self.picture = Some(Picture {
            meta: Meta {
                format: loaded.format,
                greyscale: loaded.greyscale,
                file_size: loaded.file_size,
                width: w,
                height: h,
                page: loaded.page,
                pages: loaded.pages,
                details: Vec::new(),
            },
            image: loaded.image.clone(),
            before_algorithms: None,
            before_crop: None,
            undo: Vec::new(),
            redo: Vec::new(),
        });
        self.view.selection = None;
        self.view.zoom = None;
        self.show(Window::Image);
        self.fit_window_to_picture();
        // Views of the previous file would be misleading now.
        self.refresh_tool();
        self.changed();
    }

    /// Show a picture that came from somewhere other than a file.
    pub(crate) fn show_unsaved(&mut self, image: Image, what: &'static str) {
        self.current = None;
        self.pending = None;
        self.present(&xv_core::Loaded {
            image: Arc::new(image),
            format: what,
            greyscale: false,
            file_size: 0,
            page: 0,
            pages: 1,
        });
    }

    /// Whether an animation is on screen and moving.
    pub fn animating(&self) -> bool {
        matches!(self.player, Some(Player::Playing { .. }))
    }

    fn turn_page(&mut self, by: i64) {
        // Stepping through frames by hand stops the animation.
        self.player = None;
        let Some((i, p)) = self.current.zip(self.picture.as_ref()) else {
            return;
        };
        let want = i64::from(p.meta.page) + by;
        if want < 0 || want >= i64::from(p.meta.pages) {
            self.say("No more pages.");
            return;
        }
        match xv_core::load_page(&self.files[i], want as u32) {
            Ok(l) => {
                let pages = l.pages;
                self.present(&l);
                self.say(format!("Page {} of {pages}", want + 1));
            }
            Err(e) => self.say(format!("Couldn't load page {}: {e}", want + 1)),
        }
    }

    /// Change the picture's pixels, keeping the original for "Undo All".
    pub(crate) fn edit(&mut self, f: impl FnOnce(&Image) -> Image) {
        if let Some(p) = &mut self.picture {
            p.remember();
            let new = f(&p.image);
            let resized = (new.width(), new.height()) != (p.image.width(), p.image.height());
            let old = std::mem::replace(&mut p.image, Arc::new(new));
            p.before_algorithms.get_or_insert(old);
            self.changed();
            if resized {
                self.view.selection = None;
                self.fit_window_to_picture();
            }
        }
    }

    fn copy(&mut self) -> bool {
        let Some(p) = &self.picture else {
            self.say("No image to copy from.");
            return false;
        };
        let area = self.view.selection.unwrap_or_else(|| p.image.bounds());
        self.clipboard = ops::crop(&p.image, area);
        self.say(format!("Copied {}x{}.", area.w, area.h));
        true
    }

    fn paste(&mut self, weight: u16) {
        let Some(clip) = self.clipboard.clone() else {
            self.say("Nothing has been copied yet.");
            return;
        };
        let at = self.view.selection.map_or((0, 0), |s| (s.x, s.y));
        self.edit(|i| ops::paste(i, &clip, at.0, at.1, weight));
    }

    fn clear(&mut self) {
        match self.view.selection {
            Some(r) => self.edit(|i| ops::fill(i, r, [0; 3])),
            None => self.say("Drag a rectangle on the image first."),
        }
    }

    /// Show `path`, adding it to the list if new. A file from another folder
    /// replaces a browsed folder's list with its own.
    pub(crate) fn open_path(&mut self, path: &Path) -> bool {
        let found = self.files.iter().position(|f| f == path);
        if found.is_none() && (self.folder_list || self.files.is_empty()) && path.is_file() {
            let before = std::mem::replace(&mut self.files, vec![path.to_path_buf()]);
            self.pending = None;
            self.gather_folder();
            let at = self.files.iter().position(|f| f == path).unwrap_or(0);
            self.current = None;
            if self.select(at) {
                return true;
            }
            self.files = before;
            return false;
        }
        let i = found.unwrap_or_else(|| {
            self.files.push(path.to_path_buf());
            self.files.len() - 1
        });
        let ok = self.select(i);
        if !ok && found.is_none() {
            self.files.pop();
        }
        ok
    }

    pub(crate) fn changed(&mut self) {
        self.generation += 1;
    }

    pub(crate) fn set_view_size(&mut self, w: u64, h: u64) {
        self.view.zoom = None;
        self.fullscreen = false;
        let (mut w, mut h) = (w.clamp(1, 16384), h.clamp(1, 16384));
        if w * h > MAX_VIEW_PIXELS {
            let k = (MAX_VIEW_PIXELS as f64 / (w * h) as f64).sqrt();
            (w, h) = ((w as f64 * k) as u64, (h as f64 * k) as u64);
        }
        self.view_size = (w.max(1) as u32, h.max(1) as u32);
        self.fill = true;
        self.resize = Some(self.view_size);
    }

    /// A Wayland window grows rightwards and down from where it is and cannot
    /// move itself, so growth nobody asked for is kept well inside the screen.
    pub(crate) fn largest_automatic_size(&self) -> (u32, u32) {
        (self.screen.0 * 11 / 20, self.screen.1 * 7 / 10)
    }

    /// Give the window the picture's own size, shrunk to suit the screen, so
    /// there is no border around it. XV's "Normal", applied to each picture.
    pub(crate) fn fit_window_to_picture(&mut self) {
        // With the sidebar open the window stays put, as Preview's does.
        if self.keep_size || self.fullscreen || self.sidebar.open {
            self.fill = false;
            return;
        }
        let Some(p) = &self.picture else { return };
        let (w, h) = (u64::from(p.image.width()), u64::from(p.image.height()));
        let (sw, sh) = self.largest_automatic_size();
        let (sw, sh) = (u64::from(sw), u64::from(sh));
        let (w, h) = if w <= sw && h <= sh {
            (w, h)
        } else if w * sh > h * sw {
            (sw, h * sw / w)
        } else {
            (w * sh / h, sh)
        };
        self.set_view_size(w, h);
        // Keep the picture's proportions whatever the desktop grants.
        self.fill = false;
    }

    /// Apply a geometric change to the picture and its undo copies alike.
    fn transform(&mut self, f: impl Fn(&Image) -> Image) {
        if let Some(p) = &mut self.picture {
            p.remember();
            let g = |i: &Arc<Image>| Arc::new(f(i));
            p.image = Arc::new(f(&p.image));
            p.before_algorithms = p.before_algorithms.as_ref().map(g);
            p.before_crop = p.before_crop.as_ref().map(g);
            self.view.selection = None;
            self.view.zoom = None;
            self.changed();
        }
    }

    fn crop_to(&mut self, r: Rect) {
        let Some(p) = &mut self.picture else { return };
        let Some(cropped) = ops::crop(&p.image, r) else {
            return;
        };
        if cropped == *p.image {
            return;
        }
        p.remember();
        let old = std::mem::replace(&mut p.image, Arc::new(cropped));
        p.before_crop.get_or_insert(old);
        p.before_algorithms = p
            .before_algorithms
            .as_ref()
            .and_then(|i| ops::crop(i, r).map(Arc::new));
        let (w, h) = (p.image.width(), p.image.height());
        self.view.selection = None;
        self.view.zoom = None;
        self.changed();
        self.fit_window_to_picture();
        self.say(format!("Cropped to {w}x{h}"));
    }

    /// The picture as it should be saved: edits plus 8-bit reduction.
    pub(crate) fn output_image(&self) -> Option<Image> {
        let p = self.picture.as_ref()?;
        let adjusted = ops::adjust(&p.image, self.adjust);
        Some(if self.mode8 {
            ops::quantize_256(&adjusted)
        } else {
            adjusted
        })
    }

    fn scale_view(&mut self, num: u64, den: u64) {
        let shown = self.placement(self.view_size.0, self.view_size.1);
        let (w, h) = (shown.w as u64, shown.h as u64);
        self.set_view_size((w * num / den).max(1), (h * num / den).max(1));
    }

    fn step(&mut self, forward: bool) {
        // Repeated presses move on from the file being waited for.
        let from = self.pending.map(|p| p.index).or(self.current);
        match from {
            Some(i) => self.step_from(i, forward),
            None if forward && !self.files.is_empty() && !self.go_to(0, Some(true)) => {
                self.step_from(0, true);
            }
            None => {}
        }
    }

    /// Show the next readable file, stopping at the ends of the list.
    fn step_from(&mut self, start: usize, forward: bool) {
        let mut i = start;
        loop {
            let next = if forward {
                i + 1
            } else {
                match i.checked_sub(1) {
                    Some(n) => n,
                    None => break,
                }
            };
            if next >= self.files.len() || self.go_to(next, Some(forward)) {
                break;
            }
            i = next;
        }
    }

    pub(crate) fn run(&mut self, cmd: Cmd) {
        let size = self
            .picture
            .as_ref()
            .map(|p| (u64::from(p.image.width()), u64::from(p.image.height())));
        let shown = self.placement(self.view_size.0, self.view_size.1);
        let (vw, vh) = (shown.w as u64, shown.h as u64);
        let (sw, sh) = (u64::from(self.screen.0), u64::from(self.screen.1));
        match cmd {
            Cmd::Next => self.step(true),
            Cmd::Prev => self.step(false),
            Cmd::Load => self.open_dialog(false),
            Cmd::Save if self.picture.is_some() => self.open_dialog(true),
            Cmd::Save => self.say("No image to save."),
            Cmd::Delete => self.ask_delete(),
            Cmd::DeleteEntry => self.delete(false),
            Cmd::DeleteFile => self.delete(true),
            Cmd::Trash => self.delete(true),
            Cmd::Undo => self.travel(true),
            Cmd::Redo => self.travel(false),
            Cmd::Quit => self.quit = true,
            Cmd::Crop => match self.view.selection {
                Some(r) => self.crop_to(r),
                None => self.say("Drag a rectangle on the image first."),
            },
            Cmd::Uncrop => {
                if let Some(p) = &mut self.picture {
                    if p.before_crop.is_some() {
                        p.remember();
                    }
                    if let Some(full) = p.before_crop.take() {
                        p.image = full;
                        p.before_algorithms = None;
                        self.view.selection = None;
                        self.changed();
                        self.fit_window_to_picture();
                    }
                }
            }
            Cmd::AutoCrop => {
                if let Some(r) = self.picture.as_ref().map(|p| ops::auto_crop_rect(&p.image)) {
                    self.crop_to(r);
                }
            }
            Cmd::RotateCw | Cmd::RotateCcw => {
                self.transform(|i| ops::rotate(i, cmd == Cmd::RotateCw));
                self.fit_window_to_picture();
            }
            Cmd::FlipH => self.transform(ops::flip_horizontal),
            Cmd::FlipV => self.transform(ops::flip_vertical),
            Cmd::Normal => {
                if let Some((w, h)) = size {
                    self.set_view_size(w, h);
                }
            }
            Cmd::Max => self.set_view_size(sw, sh),
            Cmd::Maxpect => {
                if let Some((w, h)) = size {
                    if w * sh > h * sw {
                        self.set_view_size(sw, h * sw / w);
                    } else {
                        self.set_view_size(w * sh / h, sh);
                    }
                }
            }
            Cmd::Double => self.scale_view(2, 1),
            Cmd::Half => self.scale_view(1, 2),
            Cmd::Grow => self.scale_view(11, 10),
            Cmd::Shrink => self.scale_view(9, 10),
            Cmd::ReAspect => {
                if let Some((w, h)) = size {
                    self.set_view_size(vw, vw * h / w);
                }
            }
            Cmd::FourByThree => self.set_view_size(vw, vw * 3 / 4),
            Cmd::IntExpand => {
                if let Some((w, h)) = size {
                    let k = |v: u64, s: u64| ((v + s / 2) / s).max(1) * s;
                    self.set_view_size(k(vw, w), k(vh, h));
                }
            }
            Cmd::Show(d) => {
                self.display = d;
                self.changed();
            }
            Cmd::Mode8(on) => {
                self.mode8 = on;
                self.changed();
            }
            Cmd::LockMode => self.lock_mode = !self.lock_mode,
            Cmd::Reduce { quick: true } => self.edit(ops::dither_332),
            Cmd::Reduce { quick: false } => self.edit(ops::quantize_256),
            Cmd::Blend => self.paste(128),
            Cmd::Copy => {
                self.copy();
            }
            Cmd::Cut => {
                if self.view.selection.is_none() {
                    self.say("Drag a rectangle on the image first.");
                } else if self.copy() {
                    self.clear();
                }
            }
            Cmd::Paste => self.paste(256),
            Cmd::Clear => self.clear(),
            Cmd::CopyRotate => self.open_tool(Tool::Rotate(false)),
            Cmd::ClearRotate => self.open_tool(Tool::Rotate(true)),
            Cmd::ColorEditor => self.open_tool(Tool::Colors),
            Cmd::Comments => self.open_tool(Tool::Comments),
            Cmd::TextView => self.open_tool(Tool::Text),
            Cmd::SetSize => self.open_tool(Tool::Size),
            Cmd::Pad => self.open_tool(Tool::Pad),
            Cmd::Annotate => self.open_tool(Tool::Annotate),
            Cmd::Grab => self.open_tool(Tool::Grab),
            Cmd::AskPrint => self.ask_print(),
            Cmd::Print => self.print(),
            Cmd::NextPage => self.turn_page(1),
            Cmd::PrevPage => self.turn_page(-1),
            Cmd::Zoom(percent) => {
                let (w, h) = self.view_size;
                self.zoom_about(
                    i64::from(w / 2),
                    i64::from(h / 2),
                    f64::from(percent) / 100.0,
                );
            }
            Cmd::Fit => {
                self.view.zoom = None;
                self.fill = false;
            }
            Cmd::ActualSize => self.zoom_to(1.0),
            Cmd::Fullscreen => self.fullscreen = !self.fullscreen,
            Cmd::Sidebar => self.toggle_sidebar(),
            Cmd::KeepSize => {
                self.keep_size = !self.keep_size;
                if !self.keep_size {
                    self.fit_window_to_picture();
                }
            }
            Cmd::UndoAll => {
                if let Some(p) = &mut self.picture {
                    if p.before_algorithms.is_some() {
                        p.remember();
                    }
                    if let Some(original) = p.before_algorithms.take() {
                        p.image = original;
                        self.view.selection = None;
                        self.changed();
                    }
                }
            }
            Cmd::Alg(alg) => {
                let area = self.view.selection;
                if let Some(p) = &mut self.picture {
                    let area = area.unwrap_or_else(|| p.image.bounds());
                    let out = ops::apply(&p.image, alg, area);
                    p.remember();
                    let old = std::mem::replace(&mut p.image, Arc::new(out));
                    p.before_algorithms.get_or_insert(old);
                    self.changed();
                    self.say(format!("{alg:?} done."));
                }
            }
            Cmd::ToggleControls => {
                // With the picture closed, the controls are all there is.
                if self.is_open(Window::Controls) && self.is_open(Window::Image) {
                    self.hide(Window::Controls);
                } else {
                    self.show(Window::Controls);
                }
            }
            Cmd::Info => {
                if self.is_open(Window::Info) {
                    self.hide(Window::Info);
                } else {
                    self.show(Window::Info);
                }
            }
            Cmd::Browser => self.open_browser(),
            Cmd::About => self.notice(&[
                concat!("xvrust ", env!("CARGO_PKG_VERSION")),
                "",
                "A from-scratch Rust rewrite in the spirit of",
                "XV, by John Bradley.",
                "",
                "Native Wayland. No unsafe code in this project.",
            ]),
            Cmd::KeyHelp => self.notice(&[
                "space / backspace : next / previous file",
                "n  m  M : normal size, max, max aspect",
                "<  >  ,  . : half, double, -10%, +10%",
                "a  4  I : re-aspect, 4x3, integer expand",
                "c  u  C : crop, uncrop, autocrop",
                "t  T  h  v : rotate right/left, flip",
                "r  d  s : raw, dithered, smooth",
                "i  ? : info, controls (or right-click)",
                "^l  ^s  ^v : load, save, visual schnauzer",
                "Alt-8 : 8/24 bit    q : quit",
                "PgUp PgDn : pages    e : color editor",
                "wheel + - : zoom    z : fit    1 : 1:1",
                "f : full screen    arrows : pan / browse",
                "w : keep window size    b : sidebar",
                "^z  ^y : undo, redo    ^Delete : to trash",
                "Alt-c x v d : copy, cut, paste, clear",
                "S  P  A : set size, pad, annotate",
                "^c  ^t  ^g  ^p : comments, text, grab, print",
            ]),
        }
    }

    /// Keys shared by the image and controls windows.
    pub(crate) fn shortcut(&mut self, key: Key, ctrl: bool, alt: bool) -> bool {
        use Algorithm as A;
        let cmd = match (ctrl, alt, key) {
            (true, _, Key::Char('l')) => Cmd::Load,
            (true, _, Key::Char('s')) => Cmd::Save,
            (true, _, Key::Char('v')) => Cmd::Browser,
            (true, _, Key::Char('a')) => Cmd::About,
            (true, _, Key::Char('q')) => Cmd::Quit,
            (true, _, Key::Char('z')) => Cmd::Undo,
            (true, _, Key::Char('y' | 'Z')) => Cmd::Redo,
            (true, _, Key::Delete | Key::Backspace) => Cmd::Trash,
            (true, _, Key::Char('c')) => Cmd::Comments,
            (true, _, Key::Char('t')) => Cmd::TextView,
            (true, _, Key::Char('g')) => Cmd::Grab,
            (true, _, Key::Char('p')) => Cmd::AskPrint,
            (false, true, Key::Char('c')) => Cmd::Copy,
            (false, true, Key::Char('x')) => Cmd::Cut,
            (false, true, Key::Char('v')) => Cmd::Paste,
            (false, true, Key::Char('d')) => Cmd::Clear,
            (false, true, Key::Char('B')) => Cmd::Blend,
            (false, true, Key::Char('t')) => Cmd::CopyRotate,
            (false, true, Key::Char('T')) => Cmd::ClearRotate,
            (false, true, Key::Char('8')) => Cmd::Mode8(!self.mode8),
            (false, true, Key::Char('u')) => Cmd::UndoAll,
            (false, true, Key::Char('b')) => Cmd::Alg(A::Blur),
            (false, true, Key::Char('s')) => Cmd::Alg(A::Sharpen),
            (false, true, Key::Char('e')) => Cmd::Alg(A::Edge),
            (false, true, Key::Char('m')) => Cmd::Alg(A::Emboss),
            (false, true, Key::Char('o')) => Cmd::Alg(A::Oil),
            (false, true, Key::Char('p')) => Cmd::Alg(A::Pixelize),
            (false, true, Key::Char('S')) => Cmd::Alg(A::Spread),
            (false, true, Key::Char('k')) => Cmd::Alg(A::Despeckle),
            (false, false, Key::Char(c)) => match c {
                ' ' => Cmd::Next,
                'q' => Cmd::Quit,
                'n' => Cmd::Normal,
                'm' => Cmd::Max,
                'M' => Cmd::Maxpect,
                '>' => Cmd::Double,
                '<' => Cmd::Half,
                '.' => Cmd::Grow,
                ',' => Cmd::Shrink,
                'a' => Cmd::ReAspect,
                '4' => Cmd::FourByThree,
                'I' => Cmd::IntExpand,
                'c' => Cmd::Crop,
                'u' => Cmd::Uncrop,
                'C' => Cmd::AutoCrop,
                't' => Cmd::RotateCw,
                'T' => Cmd::RotateCcw,
                'h' => Cmd::FlipH,
                'v' => Cmd::FlipV,
                'r' => Cmd::Show(Display::Raw),
                'd' => Cmd::Show(Display::Dithered),
                's' => Cmd::Show(Display::Smooth),
                'i' => Cmd::Info,
                '?' => Cmd::ToggleControls,
                'e' => Cmd::ColorEditor,
                '+' | '=' => Cmd::Zoom(125),
                '-' => Cmd::Zoom(80),
                'z' | '0' => Cmd::Fit,
                '1' => Cmd::ActualSize,
                'f' => Cmd::Fullscreen,
                'w' => Cmd::KeepSize,
                'b' => Cmd::Sidebar,
                'S' => Cmd::SetSize,
                'P' => Cmd::Pad,
                'A' => Cmd::Annotate,
                _ => return false,
            },
            (false, false, Key::Backspace) => Cmd::Prev,
            (false, false, Key::Delete) => Cmd::Delete,
            (false, false, Key::PageDown) => Cmd::NextPage,
            (false, false, Key::PageUp) => Cmd::PrevPage,
            _ => return false,
        };
        self.run(cmd);
        true
    }

    fn notice(&mut self, lines: &[&str]) {
        self.show(Window::Controls);
        self.popup = Some(Popup {
            window: Window::Controls,
            lines: lines.iter().map(|s| (*s).to_owned()).collect(),
            buttons: vec![("Ok", None)],
        });
    }

    fn ask_delete(&mut self) {
        let Some(i) = self.current else {
            self.say("Nothing to delete.");
            return;
        };
        self.show(Window::Controls);
        self.popup = Some(Popup {
            window: Window::Controls,
            lines: vec![
                format!("Delete '{}'?", file_name(&self.files[i])),
                String::new(),
                "List Entry removes it from the list only.".into(),
                "To Trash moves the file to the trash.".into(),
            ],
            buttons: vec![
                ("List Entry", Some(PopupAction::Cmd(Cmd::DeleteEntry))),
                ("To Trash", Some(PopupAction::Cmd(Cmd::DeleteFile))),
                ("Cancel", None),
            ],
        });
    }

    /// Step back (or forward again) through the changes to this picture.
    fn travel(&mut self, back: bool) {
        let Some(p) = &mut self.picture else { return };
        let (from, to) = if back {
            (&mut p.undo, &mut p.redo)
        } else {
            (&mut p.redo, &mut p.undo)
        };
        let Some(s) = from.pop() else {
            let what = if back { "undo" } else { "redo" };
            self.say(format!("Nothing to {what}."));
            return;
        };
        to.push(Snapshot {
            image: p.image.clone(),
            before_algorithms: p.before_algorithms.clone(),
            before_crop: p.before_crop.clone(),
        });
        p.restore(s);
        let (w, h) = (p.image.width(), p.image.height());
        self.view.selection = None;
        self.view.zoom = None;
        self.changed();
        self.fit_window_to_picture();
        self.say(format!(
            "{} ({w}x{h})",
            if back { "Undone" } else { "Redone" }
        ));
    }

    fn ask_print(&mut self) {
        if self.picture.is_none() {
            self.say("No image to print.");
            return;
        }
        self.show(Window::Controls);
        self.popup = Some(Popup {
            window: Window::Controls,
            lines: vec!["Print this image on the default printer?".into()],
            buttons: vec![
                ("Print", Some(PopupAction::Cmd(Cmd::Print))),
                ("Cancel", None),
            ],
        });
    }

    fn delete(&mut self, from_disk: bool) {
        let Some(i) = self.current else { return };
        if from_disk {
            if let Err(e) = (self.remove)(&self.files[i]) {
                self.say(format!("Couldn't move to the trash: {e}"));
                return;
            }
        }
        let gone = file_name(&self.files[i]);
        if let Some(loader) = &self.loader {
            loader.forget(&self.files[i]);
        }
        self.files.remove(i);
        self.pending = None;
        self.current = None;
        self.picture = None;
        self.view.selection = None;
        self.changed();
        if !self.files.is_empty() {
            self.select(i.min(self.files.len() - 1));
        }
        if from_disk {
            self.say(format!("Moved '{gone}' to the trash."));
        }
    }

    fn popup_layout(&self, w: i32, h: i32) -> Option<(Area, Vec<Area>)> {
        let p = self.popup.as_ref()?;
        let text = p.lines.iter().map(|l| FONT.width(l)).max().unwrap_or(0);
        let n = p.buttons.len() as i32;
        let bw = 80;
        let pw = (text + 40).max(n * (bw + 10) + 10).min(w - 4);
        let ph = p.lines.len() as i32 * FONT.line_height() + 62;
        let a = Area::new((w - pw) / 2, ((h - ph) / 2).max(2), pw, ph);
        let buttons = (0..n)
            .map(|i| {
                let x = a.x + (pw - n * (bw + 10) + 10) / 2 + i * (bw + 10);
                Area::new(x, a.y + ph - 36, bw, 24)
            })
            .collect();
        Some((a, buttons))
    }

    fn draw_popup(&mut self, c: &mut Canvas) {
        let Some((a, buttons)) = self.popup_layout(c.width(), c.height()) else {
            return;
        };
        self.view.popup_buttons = buttons.clone();
        c.fill(a.x, a.y, a.w, a.h, BG);
        c.rect(a.x - 1, a.y - 1, a.w + 1, a.h + 1, FG);
        c.bevel(a.x, a.y, a.w - 1, a.h - 1, 2, true);
        let Some(p) = &self.popup else { return };
        for (i, line) in p.lines.iter().enumerate() {
            let y = a.y + 14 + i as i32 * FONT.line_height() + FONT.ascent;
            c.text(a.x + 20, y, line);
        }
        for ((label, _), area) in p.buttons.iter().zip(buttons) {
            widgets::button(c, area, &Face::Text(label), false, true);
        }
    }

    fn popup_event(&mut self, event: Event) -> bool {
        let choice = match event {
            Event::Press {
                button: Button::Left,
                x,
                y,
            } => self
                .view
                .popup_buttons
                .iter()
                .position(|a| a.contains(x, y)),
            Event::Key {
                key: Key::Escape, ..
            } => self.popup.as_ref().map(|p| p.buttons.len() - 1),
            // Enter only confirms a plain notice, never a question that acts.
            Event::Key {
                key: Key::Enter, ..
            } => self
                .popup
                .as_ref()
                .filter(|p| p.buttons.len() == 1)
                .map(|_| 0),
            _ => None,
        };
        let Some(i) = choice else { return false };
        let Some(mut p) = self.popup.take() else {
            return false;
        };
        match p.buttons.get_mut(i).and_then(|b| b.1.take()) {
            Some(PopupAction::Cmd(cmd)) => self.run(cmd),
            Some(PopupAction::Overwrite(path)) => self.save_to(&path),
            None => {}
        }
        true
    }
}
