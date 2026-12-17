//! `glide doctor`: what is missing for glide to work on this computer, and
//! how to fix it, in plain words, as Freefall's `freefall doctor` does on
//! the Mac. It reads only names and settings: a key's value is never read
//! or shown, only whether its name is set.

#[cfg(windows)]
mod system;

use std::path::PathBuf;

use crate::model::{FreefallConfig, MODELS, Model};

/// The oldest Windows glide runs on: Windows 10 version 2004.
const OLDEST_BUILD: u32 = 19041;
const VOICE_KEY: &str = "OPENAI_API_KEY";
const MICROPHONE_PAGE: &str = "start ms-settings:privacy-microphone";
const SOUND_PAGE: &str = "start ms-settings:sound";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Status {
    Ok,
    Warn,
    Fail,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub status: Status,
    pub what: String,
    pub fix: Option<String>,
}

impl Check {
    fn ok(what: impl Into<String>) -> Self {
        Self {
            status: Status::Ok,
            what: what.into(),
            fix: None,
        }
    }

    fn warn(what: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            status: Status::Warn,
            what: what.into(),
            fix: Some(fix.into()),
        }
    }

    fn fail(what: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            status: Status::Fail,
            what: what.into(),
            fix: Some(fix.into()),
        }
    }
}

/// Where a key's name is set. The tray, started from the Start menu, sees
/// only the user's and the system's environment, not a terminal's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KeyPlace {
    Nowhere,
    ThisTerminalOnly,
    ForTheTray,
}

/// What doctor found on this computer.
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    pub windows_build: Option<u32>,
    pub brain: Option<PathBuf>,
    pub keys: Vec<(&'static str, KeyPlace)>,
    pub picked_model: Option<String>,
    pub freefall_config: FreefallConfig,
    /// Windows' privacy setting for desktop apps; None when not set at all.
    pub microphone_allowed: Option<bool>,
    pub microphone_found: bool,
    /// The running tray's brain port.
    pub tray_port: Option<u16>,
    /// Whether Ctrl+Space could be taken; None while glide's tray holds it.
    pub talk_key_free: Option<bool>,
    pub smart_app_control_on: bool,
}

impl Facts {
    fn key(&self, name: &str) -> KeyPlace {
        self.keys
            .iter()
            .find(|(n, _)| *n == name)
            .map_or(KeyPlace::Nowhere, |(_, place)| *place)
    }
}

/// Every key name glide's models read, once each.
pub fn key_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = Vec::new();
    for name in MODELS.iter().flat_map(|m| m.keys.iter().copied()) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

pub fn checks(facts: &Facts) -> Vec<Check> {
    let mut found = vec![windows(facts), brain(facts), model(facts), voice(facts)];
    found.extend(microphone(facts));
    found.push(tray(facts));
    found.extend(talk_key(facts));
    found.extend(smart_app_control(facts));
    found
}

fn windows(facts: &Facts) -> Check {
    match facts.windows_build {
        Some(build) if build >= OLDEST_BUILD => Check::ok(format!("Windows build {build}")),
        Some(build) => Check::fail(
            format!("Windows build {build} is too old"),
            "glide needs Windows 10 version 2004 (build 19041) or later: update Windows",
        ),
        None => Check::warn(
            "cannot tell the Windows version",
            "glide needs Windows 10 version 2004 (build 19041) or later",
        ),
    }
}

fn brain(facts: &Facts) -> Check {
    match &facts.brain {
        Some(python) => Check::ok(format!("brain: {}", python.display())),
        None => Check::fail(
            "no brain found next to glide",
            "reinstall glide with the one-line installer (docs/install-windows.md)",
        ),
    }
}

fn model(facts: &Facts) -> Check {
    let tray_has = |name: &str| facts.key(name) == KeyPlace::ForTheTray;
    let (model, how) = match facts.picked_model.as_deref() {
        None if facts.freefall_config.sets_planner => {
            return Check::ok("model: chosen by Freefall's own configuration");
        }
        None => (Model::first_that_can_run(&tray_has), "the first with a key"),
        Some(spec) => match Model::find(spec) {
            Some(model) => (model, "picked in glide"),
            None => return Check::ok(format!("model: {spec} (picked in glide)")),
        },
    };
    if model.keys.is_empty() {
        return match facts.picked_model {
            Some(_) => Check::ok(format!("model: {} ({how})", model.name)),
            None => Check::warn(
                "model: no model key is set, so only the offline demo runs",
                set_key_fix(VOICE_KEY),
            ),
        };
    }
    if model.can_run(&tray_has) {
        return Check::ok(format!("model: {} ({how}); its key is set", model.name));
    }
    missing_key(facts, model)
}

/// The picked model's key is not where the tray can see it.
fn missing_key(facts: &Facts, model: &Model) -> Check {
    let key = model.keys[0];
    let in_terminal = model
        .keys
        .iter()
        .any(|k| facts.key(k) == KeyPlace::ThisTerminalOnly);
    let what = if in_terminal {
        format!(
            "model: {}: {key} is set only in this terminal; glide's tray cannot see it",
            model.name
        )
    } else {
        format!("model: {}: {key} is not set", model.name)
    };
    Check::fail(what, set_key_fix(key))
}

fn voice(facts: &Facts) -> Check {
    match facts.key(VOICE_KEY) {
        KeyPlace::ForTheTray => Check::ok(format!(
            "voice: {VOICE_KEY} is set (OpenAI turns your speech into text)"
        )),
        KeyPlace::ThisTerminalOnly => Check::warn(
            format!("voice: {VOICE_KEY} is set only in this terminal; glide's tray cannot see it"),
            set_key_fix(VOICE_KEY),
        ),
        KeyPlace::Nowhere => Check::warn(
            format!(
                "voice: {VOICE_KEY} is not set, so Ctrl+Space cannot turn speech into text (typed tasks still work)"
            ),
            set_key_fix(VOICE_KEY),
        ),
    }
}

fn set_key_fix(key: &str) -> String {
    format!(
        "in PowerShell: `[Environment]::SetEnvironmentVariable(\"{key}\", \"<your key>\", \"User\")`, \
         then quit glide from its tray menu and start it again"
    )
}

fn microphone(facts: &Facts) -> Vec<Check> {
    if facts.microphone_allowed == Some(false) {
        return vec![Check::fail(
            "microphone: Windows blocks desktop apps from using it",
            format!(
                "turn on Microphone access and \"Let desktop apps access your microphone\": `{MICROPHONE_PAGE}`"
            ),
        )];
    }
    if !facts.microphone_found {
        return vec![Check::fail(
            "microphone: none found",
            format!("plug one in, or pick the input device in Sound settings: `{SOUND_PAGE}`"),
        )];
    }
    vec![Check::ok(
        "microphone: found and allowed (`glide mic` checks its level)",
    )]
}

fn tray(facts: &Facts) -> Check {
    match facts.tray_port {
        Some(port) => Check::ok(format!(
            "glide is running (its brain listens on port {port})"
        )),
        None => Check::warn(
            "glide is not running",
            "start glide from the Start menu: it lives in the tray, by the clock",
        ),
    }
}

fn talk_key(facts: &Facts) -> Option<Check> {
    match facts.talk_key_free {
        None => Some(Check::ok("talk key: glide holds Ctrl+Space")),
        Some(true) => Some(Check::ok("talk key: Ctrl+Space is free for glide")),
        Some(false) => Some(Check::fail(
            "talk key: another app already uses Ctrl+Space",
            "free Ctrl+Space in that app (keyboard or input-method switchers often take it)",
        )),
    }
}

fn smart_app_control(facts: &Facts) -> Option<Check> {
    facts.smart_app_control_on.then(|| {
        Check::warn(
            "Smart App Control is on: Windows runs only signed apps, and glide is not signed yet",
            "build glide from source, or wait for a signed release",
        )
    })
}

/// The report: one line per check, then what to fix, numbered.
pub fn render(version: &str, checks: &[Check]) -> String {
    let mut text = format!("glide doctor: {version}\n\n");
    for check in checks {
        let label = match check.status {
            Status::Ok => "ok  ",
            Status::Warn => "warn",
            Status::Fail => "FAIL",
        };
        text.push_str(&format!("  {label}  {}\n", check.what));
    }
    let fixes: Vec<&String> = checks.iter().filter_map(|c| c.fix.as_ref()).collect();
    if fixes.is_empty() {
        text.push_str("\nNothing to fix.\n");
    } else {
        text.push_str("\nTo fix:\n");
        for (number, fix) in fixes.iter().enumerate() {
            text.push_str(&format!("  {}. {fix}\n", number + 1));
        }
    }
    text.push_str("\nKey values are never read or shown, only whether each name is set.\n");
    text
}

/// Exit code: 1 when something blocks glide, else 0.
pub fn exit_code(checks: &[Check]) -> i32 {
    i32::from(checks.iter().any(|c| c.status == Status::Fail))
}

#[cfg(windows)]
pub fn run() -> i32 {
    let found = checks(&system::gather());
    print!("{}", render(&crate::version_line(), &found));
    exit_code(&found)
}

#[cfg(not(windows))]
pub fn run() -> i32 {
    eprintln!("glide doctor runs on Windows");
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn healthy() -> Facts {
        Facts {
            windows_build: Some(26100),
            brain: Some(PathBuf::from(r"C:\glide\brain\python\python.exe")),
            keys: vec![("OPENAI_API_KEY", KeyPlace::ForTheTray)],
            picked_model: None,
            freefall_config: FreefallConfig::default(),
            microphone_allowed: Some(true),
            microphone_found: true,
            tray_port: Some(8771),
            talk_key_free: None,
            smart_app_control_on: false,
        }
    }

    fn statuses(facts: &Facts) -> Vec<Status> {
        checks(facts).iter().map(|c| c.status).collect()
    }

    #[test]
    fn a_working_setup_has_nothing_to_fix() {
        let found = checks(&healthy());
        assert!(found.iter().all(|c| c.status == Status::Ok), "{found:?}");
        assert!(render("glide 1.0.0", &found).contains("Nothing to fix."));
        assert_eq!(exit_code(&found), 0);
    }

    #[test]
    fn a_key_set_only_in_this_terminal_is_one_the_tray_cannot_see() {
        let facts = Facts {
            keys: vec![("OPENAI_API_KEY", KeyPlace::ThisTerminalOnly)],
            ..healthy()
        };
        let found = checks(&facts);
        let model = &found[2];
        assert_eq!(
            model.status,
            Status::Warn,
            "only the demo can run: {model:?}"
        );
        let voice = &found[3];
        assert!(voice.what.contains("only in this terminal"), "{voice:?}");
        assert!(
            voice
                .fix
                .as_ref()
                .unwrap()
                .contains(r#"SetEnvironmentVariable("OPENAI_API_KEY""#)
        );
    }

    #[test]
    fn a_picked_model_without_its_key_fails() {
        let facts = Facts {
            picked_model: Some("anthropic:claude-haiku-5-5".into()),
            ..healthy()
        };
        let model = &checks(&facts)[2];
        assert_eq!(model.status, Status::Fail);
        assert!(
            model.what.contains("ANTHROPIC_API_KEY is not set"),
            "{model:?}"
        );
        assert_eq!(exit_code(&checks(&facts)), 1);
    }

    #[test]
    fn freefalls_own_config_chooses_when_nothing_is_picked() {
        let facts = Facts {
            freefall_config: FreefallConfig {
                sets_planner: true,
                sets_decider: true,
            },
            keys: vec![],
            ..healthy()
        };
        assert_eq!(checks(&facts)[2].status, Status::Ok);
    }

    #[test]
    fn a_blocked_microphone_points_to_its_settings_page() {
        let facts = Facts {
            microphone_allowed: Some(false),
            ..healthy()
        };
        let mic = checks(&facts)
            .into_iter()
            .find(|c| c.what.starts_with("microphone"))
            .unwrap();
        assert_eq!(mic.status, Status::Fail);
        assert!(mic.fix.unwrap().contains("ms-settings:privacy-microphone"));
    }

    #[test]
    fn a_taken_talk_key_and_old_windows_fail() {
        let facts = Facts {
            tray_port: None,
            talk_key_free: Some(false),
            windows_build: Some(18363),
            ..healthy()
        };
        let found = statuses(&facts);
        assert_eq!(found.iter().filter(|s| **s == Status::Fail).count(), 2);
        assert!(found.contains(&Status::Warn), "glide is not running");
    }

    #[test]
    fn smart_app_control_is_reported_only_when_on() {
        assert_eq!(checks(&healthy()).len(), 7);
        let facts = Facts {
            smart_app_control_on: true,
            ..healthy()
        };
        assert_eq!(checks(&facts).len(), 8);
    }

    #[test]
    fn fixes_are_numbered_and_values_are_never_shown() {
        let facts = Facts {
            keys: vec![],
            ..healthy()
        };
        let text = render("glide 1.0.0", &checks(&facts));
        assert!(text.contains("To fix:\n  1. "), "{text}");
        assert!(text.contains("never read or shown"));
    }

    #[test]
    fn every_key_name_is_checked_once() {
        let names = key_names();
        assert!(names.contains(&"OPENAI_API_KEY"));
        assert!(names.contains(&"OPENROUTER_API_KEY"));
        let mut unique = names.clone();
        unique.dedup();
        assert_eq!(unique.len(), names.len());
    }
}
