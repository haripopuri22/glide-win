//! Which models the brain uses: the planner, and the decider, which answers
//! quick questions about the screen.
//!
//! A model picked in glide wins. Without one, Freefall's own configuration
//! (`FREEFALL_PROVIDER`, `FREEFALL_DECIDER`, `~/.config/freefall/config.toml`)
//! stays in charge; without that, glide picks the first model whose key is
//! in the environment, which the brain inherits from glide.

use std::path::PathBuf;

/// A planner glide offers. Specs are Freefall's `vendor:model` strings.
#[derive(Debug, PartialEq)]
pub struct Model {
    pub name: &'static str,
    pub spec: &'static str,
    /// The environment variables Freefall reads its key from, in its own
    /// order; empty when it needs no key.
    pub keys: &'static [&'static str],
}

const OPENAI_KEYS: &[&str] = &["OPENAI_API_KEY"];
const OPENAI_DECIDER: &str = "openai:gpt-6-luna";
/// Freefall's offline heuristics: nothing leaves the computer.
const LOCAL_DECIDER: &str = "local";

/// The defaults Freefall itself uses for each vendor, and its key names.
pub const MODELS: &[Model] = &[
    Model {
        name: "OpenAI GPT-6 Luna",
        spec: "openai:gpt-6-luna",
        keys: OPENAI_KEYS,
    },
    Model {
        name: "Claude Haiku 5.5",
        spec: "anthropic:claude-haiku-5-5",
        keys: &["ANTHROPIC_API_KEY", "CLAUDE_API_KEY"],
    },
    Model {
        name: "Gemini 3.1 Flash Lite",
        spec: "gemini:gemini-3.1-flash-lite",
        keys: &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
    },
    Model {
        name: "OpenRouter: Gemini 3.1 Flash Lite",
        spec: "openrouter:google/gemini-3.1-flash-lite",
        keys: &["OPENROUTER_API_KEY"],
    },
    Model {
        name: "Demo (offline, scripted)",
        spec: "fake:demo",
        keys: &[],
    },
];

impl Model {
    pub fn find(spec: &str) -> Option<&'static Model> {
        MODELS.iter().find(|model| model.spec == spec)
    }

    pub fn can_run(&self, has_key: &impl Fn(&str) -> bool) -> bool {
        self.keys.is_empty() || self.keys.iter().any(|key| has_key(key))
    }

    /// The first model that can run. The demo needs no key, so there always is one.
    pub fn first_that_can_run(has_key: &impl Fn(&str) -> bool) -> &'static Model {
        MODELS
            .iter()
            .find(|model| model.can_run(has_key))
            .unwrap_or(&MODELS[MODELS.len() - 1])
    }
}

/// Freefall's scripted models run offline.
fn is_offline(planner: &str) -> bool {
    planner.starts_with("fake:")
}

/// What Freefall's own configuration already decides.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct FreefallConfig {
    pub sets_planner: bool,
    pub sets_decider: bool,
}

impl FreefallConfig {
    /// A config file may set either, so it counts for both.
    pub fn from_environment() -> Self {
        Self::seen_by(&has_key_in_environment)
    }

    /// As a process sees it whose environment variables `is_set` tells.
    pub fn seen_by(is_set: &impl Fn(&str) -> bool) -> Self {
        let file = freefall_config_file().is_some_and(|path| path.is_file());
        Self {
            sets_planner: file || is_set("FREEFALL_PROVIDER"),
            sets_decider: file || is_set("FREEFALL_DECIDER"),
        }
    }
}

/// `~/.config/freefall/config.toml`, where Freefall reads its settings.
fn freefall_config_file() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(
        PathBuf::from(home)
            .join(".config")
            .join("freefall")
            .join("config.toml"),
    )
}

/// The models a brain starts with; None leaves the choice to Freefall.
#[derive(Debug, Clone, PartialEq)]
pub struct BrainModels {
    pub planner: Option<String>,
    pub decider: Option<String>,
}

impl BrainModels {
    pub fn new(
        picked: Option<&str>,
        freefall: FreefallConfig,
        has_key: &impl Fn(&str) -> bool,
    ) -> Self {
        let planner = picked.map(str::to_string).or_else(|| {
            (!freefall.sets_planner).then(|| Model::first_that_can_run(has_key).spec.to_string())
        });
        Self {
            decider: Self::decider_for(planner.as_deref(), freefall, has_key),
            planner,
        }
    }

    /// An offline planner keeps its questions offline too. Otherwise
    /// OpenAI's Decisions API answers fastest; without its key the offline
    /// heuristics answer instead of failing every question.
    fn decider_for(
        planner: Option<&str>,
        freefall: FreefallConfig,
        has_key: &impl Fn(&str) -> bool,
    ) -> Option<String> {
        let decider = if planner.is_some_and(is_offline) {
            LOCAL_DECIDER
        } else if freefall.sets_decider {
            return None;
        } else if OPENAI_KEYS.iter().any(|key| has_key(key)) {
            OPENAI_DECIDER
        } else {
            LOCAL_DECIDER
        };
        Some(decider.to_string())
    }

    /// The `freefall serve` options that select them.
    pub fn arguments(&self) -> Vec<String> {
        let mut arguments = Vec::new();
        for (flag, value) in [("--provider", &self.planner), ("--decider", &self.decider)] {
            if let Some(value) = value {
                arguments.extend([flag.to_string(), value.clone()]);
            }
        }
        arguments
    }
}

/// Whether this process has a non-empty value for an environment variable.
pub fn has_key_in_environment(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn only(keys: &'static [&'static str]) -> impl Fn(&str) -> bool {
        move |name| keys.contains(&name)
    }

    const UNCONFIGURED: FreefallConfig = FreefallConfig {
        sets_planner: false,
        sets_decider: false,
    };
    const CONFIGURED: FreefallConfig = FreefallConfig {
        sets_planner: true,
        sets_decider: true,
    };

    #[test]
    fn any_of_freefalls_key_names_lets_a_model_run() {
        let gemini = Model::find("gemini:gemini-3.1-flash-lite").unwrap();
        assert!(gemini.can_run(&only(&["GOOGLE_API_KEY"])));
        assert!(!gemini.can_run(&only(&["OPENAI_API_KEY"])));
    }

    #[test]
    fn a_picked_model_wins_over_freefalls_config() {
        let models = BrainModels::new(Some("anthropic:claude-haiku-5-5"), CONFIGURED, &only(&[]));
        assert_eq!(
            models.arguments(),
            ["--provider", "anthropic:claude-haiku-5-5"]
        );
    }

    #[test]
    fn with_nothing_picked_freefalls_config_stays_in_charge() {
        let models = BrainModels::new(None, CONFIGURED, &only(&["OPENAI_API_KEY"]));
        assert!(models.arguments().is_empty());
    }

    #[test]
    fn with_nothing_configured_the_first_model_with_a_key_runs() {
        let models = BrainModels::new(None, UNCONFIGURED, &only(&["GEMINI_API_KEY"]));
        assert_eq!(
            models.arguments(),
            [
                "--provider",
                "gemini:gemini-3.1-flash-lite",
                "--decider",
                "local"
            ]
        );
        let none = BrainModels::new(None, UNCONFIGURED, &only(&[]));
        assert_eq!(none.planner.as_deref(), Some("fake:demo"));
    }

    #[test]
    fn the_decider_is_openai_only_with_its_key() {
        let with = BrainModels::new(Some("gemini:x"), UNCONFIGURED, &only(&["OPENAI_API_KEY"]));
        assert_eq!(with.decider.as_deref(), Some("openai:gpt-6-luna"));
        let without = BrainModels::new(Some("gemini:x"), UNCONFIGURED, &only(&[]));
        assert_eq!(without.decider.as_deref(), Some("local"));
    }

    #[test]
    fn the_offline_demo_never_asks_a_cloud_decider() {
        let models = BrainModels::new(Some("fake:demo"), CONFIGURED, &only(&["OPENAI_API_KEY"]));
        assert_eq!(models.decider.as_deref(), Some("local"));
    }
}
