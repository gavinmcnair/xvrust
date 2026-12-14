//! Screen grabbing and printing, done by the standard tools for each.

use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use xv_core::{Image, SaveFormat};

use crate::app::App;
use crate::Window;

/// A directory only this user can read, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> std::io::Result<Self> {
        let nanos = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos());
        let path = std::env::temp_dir().join(format!("xvr-ui-{}-{nanos}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn grab_screen(region: bool) -> Result<Image, String> {
    let scratch = Scratch::new().map_err(|e| e.to_string())?;
    let out = scratch.0.join("grab.png");
    let mut grim = Command::new("grim");
    if region {
        let pick = Command::new("slurp")
            .stderr(Stdio::null())
            .output()
            .map_err(|_| "Selecting a region needs the 'slurp' program.".to_owned())?;
        if !pick.status.success() {
            return Err("Grab cancelled.".into());
        }
        grim.arg("-g")
            .arg(String::from_utf8_lossy(&pick.stdout).trim());
    }
    let status = grim
        .arg(&out)
        .stderr(Stdio::null())
        .status()
        .map_err(|_| "Grabbing needs the 'grim' program.".to_owned())?;
    if !status.success() {
        return Err("The compositor did not allow the grab.".into());
    }
    xv_core::load(&out)
        .map(|l| (*l.image).clone())
        .map_err(|e| e.to_string())
}

pub(crate) struct Grab {
    due: Instant,
    region: bool,
}

impl App {
    /// Grab after a delay, with our own windows put away first.
    pub(crate) fn schedule_grab(&mut self, delay: u64, region: bool) {
        for w in Window::ALL {
            self.hide(w);
        }
        // A moment for the windows to disappear, even with no delay asked for.
        let wait = Duration::from_secs(delay).max(Duration::from_millis(400));
        self.grab = Some(Grab {
            due: Instant::now() + wait,
            region,
        });
    }

    /// Run a grab that has come due. Returns true if it did.
    pub(crate) fn run_grab(&mut self) -> bool {
        if self.grab.as_ref().is_none_or(|g| Instant::now() < g.due) {
            return false;
        }
        let Some(g) = self.grab.take() else {
            return false;
        };
        self.show(Window::Image);
        match grab_screen(g.region) {
            Ok(img) => self.show_unsaved(img, "screen grab"),
            Err(e) => {
                self.show(Window::Controls);
                self.say(e);
            }
        }
        true
    }

    pub(crate) fn print(&mut self) {
        let Some(img) = self.output_image() else {
            self.say("No image to print.");
            return;
        };
        let result = Scratch::new()
            .map_err(|e| e.to_string())
            .and_then(|scratch| {
                let file = scratch.0.join("print.png");
                xv_core::save(&img, &file, SaveFormat::Png, false).map_err(|e| e.to_string())?;
                // `lp` copies the file into the spool before returning.
                let out = Command::new("lp")
                    .args(["-o", "fit-to-page"])
                    .arg(&file)
                    .output()
                    .map_err(|_| "Printing needs the 'lp' program (CUPS).".to_owned())?;
                if out.status.success() {
                    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
                } else {
                    Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
                }
            });
        match result {
            Ok(job) => self.say(format!("Sent to printer: {job}")),
            Err(e) => self.say(format!("Print failed: {e}")),
        }
    }
}
