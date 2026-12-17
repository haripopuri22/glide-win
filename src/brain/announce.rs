//! Which port the running brain serves, for other glide commands
//! (`glide mcp`, a `glide` task in a terminal): one small file in the
//! user's own app-data folder holding the port and, for an owned brain, its
//! owner token on a second line, removed when that brain ends. Freefall
//! keeps its control token the same way. If two brains run, the last one
//! started is announced.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::session::owner::OwnerToken;

pub struct Announcement {
    file: PathBuf,
    port: u16,
}

impl Announcement {
    pub fn publish(file: &Path, port: u16, owner: Option<&OwnerToken>) -> io::Result<Self> {
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        let token = owner
            .map(|o| format!("\n{}", o.secret()))
            .unwrap_or_default();
        fs::write(file, format!("{port}{token}"))?;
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
    fs::read_to_string(file)
        .ok()?
        .lines()
        .next()?
        .trim()
        .parse()
        .ok()
}

/// The owner token of the brain announced on `port`, if it has one.
pub fn announced_owner(file: &Path, port: u16) -> Option<OwnerToken> {
    let text = fs::read_to_string(file).ok()?;
    let mut lines = text.lines();
    let announced: u16 = lines.next()?.trim().parse().ok()?;
    (announced == port)
        .then(|| OwnerToken::parse(lines.next()?.trim()).ok())
        .flatten()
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
        let announcement = Announcement::publish(&file, 5123, None).unwrap();
        assert_eq!(announced_port(&file), Some(5123));
        drop(announcement);
        assert_eq!(announced_port(&file), None);
    }

    #[test]
    fn an_older_brain_leaves_a_newer_ones_announcement() {
        let file = file("newer");
        let older = Announcement::publish(&file, 5123, None).unwrap();
        let _newer = Announcement::publish(&file, 6123, None).unwrap();
        drop(older);
        assert_eq!(announced_port(&file), Some(6123));
    }

    #[test]
    fn an_owned_brains_token_goes_only_with_its_port() {
        let file = file("owner");
        let token = OwnerToken::generate().unwrap();
        let _announcement = Announcement::publish(&file, 5124, Some(&token)).unwrap();
        assert_eq!(announced_port(&file), Some(5124));
        let found = announced_owner(&file, 5124).unwrap();
        assert_eq!(found.secret(), token.secret());
        assert!(announced_owner(&file, 5125).is_none());
    }
}
