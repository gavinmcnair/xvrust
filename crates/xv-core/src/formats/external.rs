//! Formats with no suitable Rust decoder, handed to standard tools.
//!
//! The tool runs as a separate process, with a private copy of the file under a
//! fixed name (so a file name can never be read as an option), no shell, a time
//! limit and, where `bwrap` is installed, no network and no view of the home
//! directory.

use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use super::{modern, Decoded};
use crate::Error;

const TIME_LIMIT: Duration = Duration::from_secs(30);

struct Tool {
    program: &'static str,
    /// `{in}` and `{out}` stand for the input and output files.
    args: &'static [&'static str],
}

struct Kind {
    name: &'static str,
    input: &'static str,
    output: &'static str,
    tools: &'static [Tool],
    install: &'static str,
}

const HEIF_TOOLS: &[Tool] = &[
    Tool {
        program: "heif-dec",
        args: &["{in}", "{out}"],
    },
    Tool {
        program: "heif-convert",
        args: &["{in}", "{out}"],
    },
];

const HEIC: Kind = Kind {
    name: "HEIC",
    input: "in.heic",
    output: "out.png",
    tools: HEIF_TOOLS,
    install: "libheif-examples",
};

const AVIF: Kind = Kind {
    name: "AVIF",
    input: "in.avif",
    output: "out.png",
    tools: HEIF_TOOLS,
    install: "libheif-examples",
};

const RAW: Kind = Kind {
    name: "camera RAW",
    input: "in.raw",
    output: "out.tiff",
    tools: &[Tool {
        program: "dcraw_emu",
        args: &["-w", "-T", "-Z", "{out}", "{in}"],
    }],
    install: "libraw-bin",
};

const POSTSCRIPT: Kind = Kind {
    name: "PostScript (page 1)",
    input: "in.ps",
    output: "out.png",
    tools: &[Tool {
        program: "gs",
        args: &[
            "-dSAFER",
            "-dBATCH",
            "-dNOPAUSE",
            "-dQUIET",
            "-dFirstPage=1",
            "-dLastPage=1",
            "-dEPSCrop",
            "-dTextAlphaBits=4",
            "-dGraphicsAlphaBits=4",
            "-r144",
            "-sDEVICE=png16m",
            "-sOutputFile={out}",
            "{in}",
        ],
    }],
    install: "ghostscript",
};

const RAW_EXTENSIONS: &[&str] = &[
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "dng", "erf", "kdc", "mef", "mrw", "nef", "nrw",
    "orf", "pef", "raf", "raw", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
];

fn kind(data: &[u8], ext: &str) -> Option<&'static Kind> {
    // Most RAW files look like TIFF, so the extension has to decide.
    if RAW_EXTENSIONS.contains(&ext) {
        return Some(&RAW);
    }
    if data.starts_with(b"%!") || data.starts_with(&[0xc5, 0xd0, 0xd3, 0xc6]) {
        return Some(&POSTSCRIPT);
    }
    if data.get(4..8) == Some(b"ftyp") {
        return match data.get(8..12)? {
            b"avif" | b"avis" => Some(&AVIF),
            b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" | b"mif1" | b"msf1" => {
                Some(&HEIC)
            }
            _ => None,
        };
    }
    None
}

pub(super) fn try_decode(data: &[u8], ext: &str) -> Option<Result<Decoded, Error>> {
    kind(data, ext).map(|k| run(k, data))
}

fn find(program: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(program))
        .find(|p| p.is_file())
}

/// A directory only this user can read, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> std::io::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::UNIX_EPOCH
            .elapsed()
            .map_or(0, |d| d.subsec_nanos());
        let path = std::env::temp_dir().join(format!("xvr-{}-{n}-{nanos}", std::process::id()));
        // Fails if the path exists, so nobody can plant it first.
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The command for `program`, wrapped in a sandbox if `bwrap` is available.
fn sandboxed(program: &Path, dir: &Path) -> Command {
    let Some(bwrap) = find("bwrap") else {
        let mut c = Command::new(program);
        c.current_dir(dir);
        return c;
    };
    let mut c = Command::new(bwrap);
    c.args(["--unshare-all", "--die-with-parent", "--new-session"]);
    c.args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]);
    for path in [
        "/usr",
        "/etc",
        "/var/lib/ghostscript",
        "/var/cache/fontconfig",
    ] {
        c.args(["--ro-bind-try", path, path]);
    }
    for link in ["bin", "lib", "lib64", "sbin"] {
        c.args(["--symlink", &format!("usr/{link}"), &format!("/{link}")]);
    }
    c.arg("--bind").arg(dir).arg(dir);
    c.arg("--chdir").arg(dir);
    c.arg("--").arg(program);
    c
}

fn run(kind: &'static Kind, data: &[u8]) -> Result<Decoded, Error> {
    let Some((tool, program)) = kind.tools.iter().find_map(|t| Some((t, find(t.program)?))) else {
        return Err(Error::Missing {
            format: kind.name,
            package: kind.install,
        });
    };
    let scratch = Scratch::new()?;
    let input = scratch.0.join(kind.input);
    let output = scratch.0.join(kind.output);
    fs::write(&input, data)?;

    let mut command = sandboxed(&program, &scratch.0);
    for arg in tool.args {
        let arg = arg
            .replace("{in}", &input.to_string_lossy())
            .replace("{out}", &output.to_string_lossy());
        command.arg(arg);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > TIME_LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::Invalid("the external decoder took too long"));
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    // Never follow a link the tool may have left behind.
    if !status.success() || !fs::symlink_metadata(&output).is_ok_and(|m| m.is_file()) {
        return Err(Error::Invalid(
            "the external decoder could not read this file",
        ));
    }
    let result = fs::read(&output)?;
    let mut decoded = modern::with_image_crate(&result, "")?;
    decoded.format = kind.name;
    Ok(decoded)
}
