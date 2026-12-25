//! `glide doctor`: what is missing for glide to work on this computer, and
//! how to fix it, in plain words, as Freefall's `freefall doctor` does on
//! the Mac. It reads only names and settings: a key's value is never read
//! or shown, only whether its name is set.

#[cfg(windows)]
mod system;

use std::path::PathBuf;

use crate::model::{FreefallConfig, MODELS, Model};
use crate::tray::state::TrayState;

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
    /// Set for the user, but after the running tray started: it sees the
    /// key once it starts again.
    SinceGlideStarted,
    ForTheTray,
}

/// Who has Ctrl+Space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TalkKey {
    HeldByGlide,
    /// glide is not running, and the keys could be taken.
    Free,
    /// Another app has them: glide's tray could not take them, or, with no
    /// tray running, doctor could not.
    Taken,
    /// The user turned hold-to-talk off in the tray menu.
    Off,
    /// The running tray did not say.
    Unknown,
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
    pub tray_running: bool,
    /// The running tray's brain port, when its brain answers.
    pub brain_port: Option<u16>,
    pub talk_key: TalkKey,
    pub smart_app_control_on: bool,
    /// Whether Windows' speech engine can listen for "Hey glide"; None
    /// when hands-free is off, so not checked.
    pub hands_free: Option<Result<(), String>>,
    /// `confirm=never`: glide asks before no step.
    pub never_ask: bool,
}

impl Facts {
    fn has_key_since_glide_started(&self) -> bool {
        self.keys
            .iter()
            .any(|(_, place)| *place == KeyPlace::SinceGlideStarted)
    }

    fn key(&self, name: &str) -> KeyPlace {
        self.keys
            .iter()
            .find(|(n, _)| *n == name)
            .map_or(KeyPlace::Nowhere, |(_, place)| *place)
    }
}

/// Where a name is set, as the running tray sees it. A tray that wrote
/// down the names it started with is believed: a name it lists is its own,
/// even one set only in the terminal that started it; one it does not list
/// but the user's environment now has was set after it started. An older
/// tray that wrote nothing is taken at the registry's word.
pub fn as_the_tray_sees(place: KeyPlace, name: &str, tray: Option<&TrayState>) -> KeyPlace {
    let Some(tray) = tray else {
        return place;
    };
    match place {
        _ if tray.keys.iter().any(|k| k == name) => KeyPlace::ForTheTray,
        KeyPlace::ForTheTray => KeyPlace::SinceGlideStarted,
        other => other,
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

/// The names the tray records at start: the model keys, and Freefall's
/// own model choice.
pub fn tracked_names() -> Vec<&'static str> {
    let mut names = key_names();
    names.extend(["FREEFALL_PROVIDER", "FREEFALL_DECIDER"]);
    names
}

pub fn checks(facts: &Facts) -> Vec<Check> {
    let mut found = vec![windows(facts), brain(facts)];
    found.extend(model(facts));
    found.push(voice(facts));
    found.extend(microphone(facts));
    found.push(tray(facts));
    found.push(talk_key(facts));
    found.push(hands_free(facts));
    found.extend(never_ask(facts));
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

/// The model the tray will run, as `run_brain` chooses it: the model picked
/// in glide if it is known and its key is set, else Freefall's own
/// configuration, else the first model with a key. A pick the tray drops is
/// said first.
fn model(facts: &Facts) -> Vec<Check> {
    let tray_has = |name: &str| facts.key(name) == KeyPlace::ForTheTray;
    let picked = facts.picked_model.as_deref();
    let usable = picked
        .and_then(Model::find)
        .filter(|model| model.can_run(&tray_has) && model.is_served());
    let mut found: Vec<Check> = picked
        .filter(|_| usable.is_none())
        .map(|spec| dropped_pick(facts, spec))
        .into_iter()
        .collect();
    found.push(match usable {
        Some(model) => picked_check(model, picked.unwrap_or_default()),
        None if facts.freefall_config.sets_planner => {
            Check::ok("model: chosen by Freefall's own configuration")
        }
        None => match Model::first_that_can_run(&tray_has) {
            model if model.is_scripted() && facts.has_key_since_glide_started() => Check::warn(
                "model: a model key was set after glide started, so only the offline demo runs",
                RESTART_FIX,
            ),
            model if model.is_scripted() => Check::warn(
                "model: no model key is set, so only the offline demo runs",
                set_key_fix(VOICE_KEY),
            ),
            model => Check::ok(format!(
                "model: {} (the first with a key)",
                model.default_spec()
            )),
        },
    });
    found
}

/// The model picked in glide, which runs: one other than its provider's
/// default is said, as a mistyped name fails only when a task runs.
fn picked_check(provider: &Model, spec: &str) -> Check {
    if spec == provider.default_spec() {
        return Check::ok(format!("model: {spec} (picked in glide), ready"));
    }
    Check::warn(
        format!(
            "model: {spec} (picked in glide) is not {}'s usual {}",
            provider.name, provider.default_model
        ),
        "if tasks fail, check the model's name with its provider, or pick the usual one: \
         right-click glide's tray icon, Model",
    )
}

/// Why the tray drops the model picked in glide.
fn dropped_pick(facts: &Facts, spec: &str) -> Check {
    let Some(model) = Model::find(spec) else {
        return Check::warn(
            format!("model: the picked model {spec:?} is unknown to this glide, so it is ignored"),
            "pick a model again: right-click glide's tray icon, Model",
        );
    };
    let Some(&key) = model.keys.first() else {
        return Check::warn(
            format!(
                "model: {spec} is picked, but Ollama does not answer on this PC, so glide uses another model"
            ),
            format!(
                "start Ollama (from ollama.com), run `ollama pull {}`, then restart glide",
                spec.split_once(':').map_or(model.default_model, |(_, m)| m)
            ),
        );
    };
    let place = |wanted| model.keys.iter().any(|k| facts.key(k) == wanted);
    let (where_set, fix) = if place(KeyPlace::SinceGlideStarted) {
        ("was set after glide started", RESTART_FIX.to_string())
    } else if place(KeyPlace::ThisTerminalOnly) {
        (
            "is set only in this terminal, where glide's tray cannot see it",
            set_key_fix(key),
        )
    } else {
        ("is not set", set_key_fix(key))
    };
    Check::warn(
        format!(
            "model: {} is picked, but {key} {where_set}, so glide uses another model",
            model.name
        ),
        fix,
    )
}

fn voice(facts: &Facts) -> Check {
    match facts.key(VOICE_KEY) {
        KeyPlace::SinceGlideStarted => Check::warn(
            format!("voice: {VOICE_KEY} was set after glide started, so glide cannot use it yet"),
            RESTART_FIX,
        ),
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

const RESTART_FIX: &str = "quit glide from its tray menu and start it again";

fn set_key_fix(key: &str) -> String {
    format!(
        "save it in glide: `glide key set {key}` and paste the key when asked, \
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
    match (facts.tray_running, facts.brain_port) {
        (true, Some(port)) => Check::ok(format!(
            "glide is running (its brain listens on port {port})"
        )),
        (true, None) => Check::warn(
            "glide is running, but its brain is not answering",
            "wait a few seconds and run doctor again; if it stays, read \
             %LOCALAPPDATA%\\glide\\logs\\brain.log, or quit glide and start it again",
        ),
        (false, _) => Check::warn(
            "glide is not running",
            "start glide from the Start menu: it lives in the tray, by the clock",
        ),
    }
}

fn talk_key(facts: &Facts) -> Check {
    match facts.talk_key {
        TalkKey::HeldByGlide => Check::ok("talk key: glide holds Ctrl+Space"),
        TalkKey::Free => Check::ok("talk key: Ctrl+Space is free for glide"),
        TalkKey::Taken => Check::fail(
            "talk key: another app already uses Ctrl+Space, so hold-to-talk is off",
            "free Ctrl+Space in that app (keyboard or input-method switchers often take it), \
             then quit glide and start it again",
        ),
        TalkKey::Off => {
            Check::ok("talk key: Ctrl+Space is off (tray menu: Hold Ctrl+Space to talk)")
        }
        TalkKey::Unknown => Check::warn(
            "talk key: cannot tell whether glide got Ctrl+Space",
            "quit glide from its tray menu and start it again",
        ),
    }
}

fn hands_free(facts: &Facts) -> Check {
    match &facts.hands_free {
        None => Check::ok("hands-free: off (tray menu: Listen for \"Hey glide\")"),
        Some(Ok(())) => {
            Check::ok("hands-free: Windows' speech engine can listen for \"Hey glide\"")
        }
        Some(Err(why)) => Check::fail(
            format!("hands-free: {why}"),
            "add English (United States) under Speech language: `start ms-settings:speech`, \
             then quit glide and start it again",
        ),
    }
}

fn never_ask(facts: &Facts) -> Option<Check> {
    facts.never_ask.then(|| {
        Check::warn(
            "every box is off (confirm=never): glide sends, deletes and pays without asking",
            "remove the line confirm=never from %LOCALAPPDATA%\\glide\\settings.txt to have the boxes back",
        )
    })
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
    let mut fixes: Vec<&String> = Vec::new();
    for fix in checks.iter().filter_map(|c| c.fix.as_ref()) {
        if !fixes.contains(&fix) {
            fixes.push(fix);
        }
    }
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
            tray_running: true,
            brain_port: Some(8771),
            talk_key: TalkKey::HeldByGlide,
            smart_app_control_on: false,
            hands_free: Some(Ok(())),
            never_ask: false,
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
                .contains("glide key set OPENAI_API_KEY")
        );
    }

    #[test]
    fn a_pick_the_tray_drops_is_said_with_the_model_it_runs_instead() {
        let facts = Facts {
            picked_model: Some("anthropic:claude-haiku-5-5".into()),
            ..healthy()
        };
        let found = checks(&facts);
        assert_eq!(found[2].status, Status::Warn);
        assert!(
            found[2].what.contains("ANTHROPIC_API_KEY is not set"),
            "{:?}",
            found[2]
        );
        assert!(
            found[3].what.contains("openai:gpt-6-luna"),
            "{:?}",
            found[3]
        );
        let unknown = Facts {
            picked_model: Some("nosuch:model".into()),
            ..healthy()
        };
        assert!(checks(&unknown)[2].what.contains("unknown to this glide"));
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
    fn every_box_off_is_warned_about() {
        let never = Facts {
            never_ask: true,
            ..healthy()
        };
        let warned = checks(&never);
        let line = warned
            .iter()
            .find(|c| c.what.contains("confirm=never"))
            .unwrap();
        assert_eq!(line.status, Status::Warn);
        assert!(
            !checks(&healthy())
                .iter()
                .any(|c| c.what.contains("confirm=never"))
        );
    }

    #[test]
    fn hands_free_is_checked_only_when_on_and_says_how_to_get_the_engine() {
        let off = Facts {
            hands_free: None,
            ..healthy()
        };
        assert_eq!(statuses(&off), statuses(&healthy()));
        let failing = Facts {
            hands_free: Some(Err("no English (United States) recognizer".into())),
            ..healthy()
        };
        let check = checks(&failing)
            .into_iter()
            .find(|c| c.what.starts_with("hands-free"))
            .unwrap();
        assert_eq!(check.status, Status::Fail);
        assert!(check.fix.unwrap().contains("ms-settings:speech"));
    }

    #[test]
    fn a_taken_talk_key_and_old_windows_fail() {
        let facts = Facts {
            talk_key: TalkKey::Taken,
            windows_build: Some(18363),
            ..healthy()
        };
        let found = statuses(&facts);
        assert_eq!(found.iter().filter(|s| **s == Status::Fail).count(), 2);
    }

    #[test]
    fn a_key_set_after_glide_started_asks_for_a_restart() {
        let facts = Facts {
            keys: vec![("OPENAI_API_KEY", KeyPlace::SinceGlideStarted)],
            ..healthy()
        };
        let found = checks(&facts);
        assert!(
            found[2].what.contains("after glide started"),
            "{:?}",
            found[2]
        );
        assert!(
            found[3].what.contains("after glide started"),
            "{:?}",
            found[3]
        );
        assert_eq!(found[3].fix.as_deref(), Some(RESTART_FIX));
        let text = render("glide 1.0.0", &found);
        assert_eq!(text.matches(RESTART_FIX).count(), 1, "said once: {text}");
    }

    #[test]
    fn the_running_trays_record_decides_where_a_key_is_its_own() {
        let tray = TrayState {
            talk_key: crate::tray::state::TalkKeyHold::Held,
            keys: vec!["OPENAI_API_KEY".into()],
        };
        let sees = |place, name| as_the_tray_sees(place, name, Some(&tray));
        assert_eq!(
            sees(KeyPlace::Nowhere, "OPENAI_API_KEY"),
            KeyPlace::ForTheTray,
            "set in the terminal that started the tray"
        );
        assert_eq!(
            sees(KeyPlace::ForTheTray, "GEMINI_API_KEY"),
            KeyPlace::SinceGlideStarted
        );
        assert_eq!(
            sees(KeyPlace::ThisTerminalOnly, "GEMINI_API_KEY"),
            KeyPlace::ThisTerminalOnly
        );
        assert_eq!(
            as_the_tray_sees(KeyPlace::ForTheTray, "GEMINI_API_KEY", None),
            KeyPlace::ForTheTray,
            "an older tray wrote nothing"
        );
    }

    #[test]
    fn the_tray_records_freefalls_own_model_choice_too() {
        let names = tracked_names();
        assert!(names.contains(&"FREEFALL_PROVIDER") && names.contains(&"FREEFALL_DECIDER"));
    }

    #[test]
    fn a_tray_whose_brain_does_not_answer_is_not_blamed_on_the_talk_key() {
        let facts = Facts {
            brain_port: None,
            ..healthy()
        };
        let found = checks(&facts);
        assert!(
            found
                .iter()
                .any(|c| c.what.contains("brain is not answering"))
        );
        assert_eq!(exit_code(&found), 0);
    }

    #[test]
    fn smart_app_control_is_reported_only_when_on() {
        assert_eq!(checks(&healthy()).len(), 8);
        let facts = Facts {
            smart_app_control_on: true,
            ..healthy()
        };
        assert_eq!(checks(&facts).len(), 9);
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
