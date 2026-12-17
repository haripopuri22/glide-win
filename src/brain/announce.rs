//! Which port the running brain serves, for other glide commands
//! (`glide mcp`): one small file holding the port, removed when that brain
//! ends. If two brains run, the last one started is announced.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub struct Announcement {
    file: PathBuf,
    port: u16,
}

impl Announcement {
    pub fn publish(file: &Path, port: u16) -> io::Result<Self> {
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(file, port.to_string())?;
        Ok(Self {
            file: file.to_path_buf(),
            port,
        })
    }
}

impl Drop for Announcement {
    /// Removes the file unless a later brain has announced itself there.
    fn drop(&mut self) {
        if announced_port(&self.file) == Some(self.port) {
            let _ = fs::remove_file(&self.file);
        }
    }
}

pub fn announced_port(file: &Path) -> Option<u16> {
    fs::read_to_string(file).ok()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(test: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("glide-announce-{}-{test}", std::process::id()))
            .join("brain.port")
    }

    #[test]
    fn a_brain_is_announced_until_it_ends() {
        let file = file("ends");
        let announcement = Announcement::publish(&file, 5123).unwrap();
        assert_eq!(announced_port(&file), Some(5123));
        drop(announcement);
        assert_eq!(announced_port(&file), None);
    }

    #[test]
    fn an_older_brain_leaves_a_newer_ones_announcement() {
        let file = file("newer");
        let older = Announcement::publish(&file, 5123).unwrap();
        let _newer = Announcement::publish(&file, 6123).unwrap();
        drop(older);
        assert_eq!(announced_port(&file), Some(6123));
    }
}
