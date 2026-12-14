//! Decode each file named and say what it was:
//! `cargo run -p xv-core --example identify -- FILES...`
//! With `XVR_DUMP=dir` set, each picture is also written there as a PNG.

fn main() {
    for path in std::env::args_os().skip(1) {
        let name = std::path::Path::new(&path).display().to_string();
        match xv_core::load(path.as_ref()) {
            Ok(l) => {
                let (w, h) = (l.image.width(), l.image.height());
                println!("ok   {} {w}x{h}  {name}", l.format);
                if let Some(dir) = std::env::var_os("XVR_DUMP") {
                    let stem = std::path::Path::new(&path).file_name().unwrap_or_default();
                    let out = std::path::Path::new(&dir).join(stem).with_extension("png");
                    if let Err(e) = xv_core::save(&l.image, &out, xv_core::SaveFormat::Png, false) {
                        println!("     not dumped: {e}");
                    }
                }
            }
            Err(e) => println!("FAIL {e}  {name}"),
        }
    }
}
