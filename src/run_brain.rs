//! `glide brain`: start Freefall's brain on a free loopback port and keep it
//! running until it is stopped (Ctrl+C).

use std::path::{Path, PathBuf};
use std::time::Duration;

use std::io;

use crate::brain::{
    BrainProcess, Endpoint, GLIDE_PORT, Launch, bundled_python, free_loopback_port,
    loopback_port_preferring,
};
use crate::keys::has_key;
use crate::model::{BrainModels, FreefallConfig, Model};
use crate::session::owner::OwnerToken;
use crate::settings::{Settings, settings_file};

/// Python's imports on a cold start can take several seconds.
const START_TIMEOUT: Duration = Duration::from_secs(30);

/// `model` is a Freefall spec; without one, the model picked in the tray.
pub fn run(python: Option<PathBuf>, model: Option<String>) -> i32 {
    let models = brain_models(model.as_deref());
    let planner = models
        .planner
        .as_deref()
        .unwrap_or("Freefall's configured model");
    // A token from the environment makes this brain serve only glide
    // sessions that carry it, as the tray's does (for tests and scripts).
    let owner = match OwnerToken::from_environment() {
        Ok(owner) => owner,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    match start(python, &models, free_loopback_port(), owner.as_ref()) {
        Ok(mut brain) => {
            let url = brain.endpoint().session_url();
            println!("brain listening at {url} with {planner} (Ctrl+C stops it)");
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

/// The models for a brain: `model` if given, else the one picked in the
/// tray if its key is still set; see `BrainModels::new` for the rest.
pub fn brain_models(model: Option<&str>) -> BrainModels {
    let picked = model.map(str::to_string).or_else(picked_spec);
    BrainModels::new(
        picked.as_deref(),
        FreefallConfig::from_environment(),
        &has_key,
    )
}

/// The spec picked in the tray, while its provider can run.
fn picked_spec() -> Option<String> {
    let saved = Settings::load(&settings_file()).model?;
    Model::find(&saved)
        .filter(|provider| provider.can_run(&has_key) && provider.is_served())
        .map(|_| saved)
}

/// Start a brain with these models: the given Python, or the first one
/// found (see `python_candidates`).
/// The tray's brain: on glide's own port when it is free, and announced to
/// `glide mcp` until it ends. A `glide brain` from a terminal is neither, so
/// it never takes the tray's place.
pub fn start_for_tray(
    models: &BrainModels,
    owner: Option<&OwnerToken>,
) -> Result<BrainProcess, String> {
    let mut brain = start(None, models, loopback_port_preferring(GLIDE_PORT), owner)?;
    // Without it only `glide mcp` misses this brain; the brain still runs.
    if let Err(e) = brain.announce(&announce_file(), owner) {
        eprintln!("cannot announce the brain to glide mcp: {e}");
    }
    Ok(brain)
}

pub fn start(
    python: Option<PathBuf>,
    models: &BrainModels,
    port: io::Result<u16>,
    owner: Option<&OwnerToken>,
) -> Result<BrainProcess, String> {
    let python = match python {
        Some(path) => path,
        None => find_python(&python_candidates(), |p| p.is_file()).ok_or_else(no_python_message)?,
    };
    let port = port.map_err(|e| format!("no free loopback port: {e}"))?;
    let launch = Launch::freefall_serve(&python, Endpoint { port }, models, &log_file());
    BrainProcess::start(&launch, START_TIMEOUT, owner).map_err(|e| e.to_string())
}

/// `%LOCALAPPDATA%\glide\brain.port`: the running brain's port.
pub fn announce_file() -> PathBuf {
    crate::data_folder().join("brain.port")
}

/// The first candidate that exists.
pub fn find_python(candidates: &[PathBuf], exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    candidates.iter().find(|path| exists(path)).cloned()
}

/// The brain bundled next to glide, then the one Freefall's own Windows
/// installer puts in Program Files.
pub fn python_candidates() -> Vec<PathBuf> {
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

pub fn no_python_message() -> String {
    let looked: Vec<String> = python_candidates()
        .iter()
        .map(|p| format!("  {}", p.display()))
        .collect();
    format!(
        "no brain found. Looked for:\n{}\nInstall Freefall for Windows, or pass glide brain --python PATH\\python.exe",
        looked.join("\n")
    )
}

/// `%LOCALAPPDATA%\glide\logs\brain.log`.
pub fn log_file() -> PathBuf {
    crate::data_folder().join("logs").join("brain.log")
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
