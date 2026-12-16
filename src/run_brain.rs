//! `glide brain`: start Freefall's brain on a free loopback port and keep it
//! running until it is stopped (Ctrl+C).

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::brain::{BrainProcess, Endpoint, Launch, bundled_python, free_loopback_port};

/// Python's imports on a cold start can take several seconds.
const START_TIMEOUT: Duration = Duration::from_secs(30);

pub fn run(python: Option<PathBuf>) -> i32 {
    match start(python) {
        Ok(mut brain) => {
            let url = brain.endpoint().session_url();
            println!("brain listening at {url} (Ctrl+C stops it)");
            println!("in another terminal: glide --brain {url} --text \"...\"");
            match brain.wait() {
                Ok(status) if status.success() => 0,
                Ok(status) => {
                    eprintln!("the brain stopped ({status}); see {}", log_file().display());
                    1
                }
                Err(e) => {
                    eprintln!("lost the brain: {e}");
                    1
                }
            }
        }
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

/// Start a brain: the given Python, or the first one found (see
/// `python_candidates`).
pub fn start(python: Option<PathBuf>) -> Result<BrainProcess, String> {
    let python = match python {
        Some(path) => path,
        None => find_python(&python_candidates(), |p| p.is_file()).ok_or_else(no_python_message)?,
    };
    let port = free_loopback_port().map_err(|e| format!("no free loopback port: {e}"))?;
    let launch = Launch::freefall_serve(&python, Endpoint { port }, &log_file());
    BrainProcess::start(&launch, START_TIMEOUT).map_err(|e| e.to_string())
}

/// The first candidate that exists.
fn find_python(candidates: &[PathBuf], exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    candidates.iter().find(|path| exists(path)).cloned()
}

/// The brain bundled next to glide, then the one Freefall's own Windows
/// installer puts in Program Files.
fn python_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(app_dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        candidates.push(bundled_python(&app_dir));
    }
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        candidates.push(bundled_python(
            &PathBuf::from(program_files).join("Freefall"),
        ));
    }
    candidates
}

fn no_python_message() -> String {
    let looked: Vec<String> = python_candidates()
        .iter()
        .map(|p| format!("  {}", p.display()))
        .collect();
    format!(
        "no brain found. Looked for:\n{}\nInstall Freefall for Windows, or pass glide brain --python PATH\\python.exe",
        looked.join("\n")
    )
}

/// `%LOCALAPPDATA%\glide\logs\brain.log`, or the temp folder without one.
pub fn log_file() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("glide").join("logs").join("brain.log")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_python_that_exists_wins() {
        let candidates = [PathBuf::from("a"), PathBuf::from("b"), PathBuf::from("c")];
        let found = find_python(&candidates, |p| p != Path::new("a"));
        assert_eq!(found, Some(PathBuf::from("b")));
        assert_eq!(find_python(&candidates, |_| false), None);
    }

    #[test]
    fn the_log_is_named_for_the_brain() {
        assert!(log_file().ends_with(Path::new("glide").join("logs").join("brain.log")));
    }
}
