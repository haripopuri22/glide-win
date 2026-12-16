//! glide in the tray, with no console window.

#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    std::process::exit(glide::tray::run());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("glide-tray runs on Windows only");
    std::process::exit(1);
}
