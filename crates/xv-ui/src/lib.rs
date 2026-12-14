//! xvrust's user interface, drawn in software and independent of any window
//! system: windows are pixel buffers, input arrives as [`Event`]s.

pub mod app;
mod art;
mod browser;
pub mod canvas;
mod controls;
mod files;
mod info;
mod loader;
mod original_art;
mod player;
mod sidebar;
mod system;
mod thumbs;
mod tools;
mod view;
mod widgets;

pub use app::App;
pub use canvas::Canvas;

/// The top-level windows. On Wayland each one is its own toplevel surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Window {
    Image,
    Controls,
    Files,
    Info,
    Browser,
    /// The colour editor, the other small dialogs and the text viewer.
    Tool,
}

impl Window {
    pub const ALL: [Window; 6] = [
        Self::Image,
        Self::Controls,
        Self::Files,
        Self::Info,
        Self::Browser,
        Self::Tool,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Escape,
    Backspace,
    Delete,
    Tab,
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
}

/// An input event, in the coordinates of the window it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Move {
        x: i32,
        y: i32,
    },
    Press {
        button: Button,
        x: i32,
        y: i32,
    },
    Release {
        button: Button,
        x: i32,
        y: i32,
    },
    /// Zoom the picture about `(x, y)`; 120 units is one notch of a mouse
    /// wheel, and positive is closer.
    Zoom {
        x: i32,
        y: i32,
        amount: i32,
    },
    /// Drag the picture by this many device pixels.
    Pan {
        dx: i32,
        dy: i32,
    },
    /// Positive `lines` scrolls towards the end.
    Wheel {
        x: i32,
        y: i32,
        lines: i32,
    },
    Key {
        key: Key,
        ctrl: bool,
        alt: bool,
    },
    Resize {
        w: u32,
        h: u32,
    },
    Close,
}
