//! Which models the brain uses: the planner, and the decider, which answers
//! quick questions about the screen.
//!
//! A model picked in glide wins. Without one, Freefall's own configuration
//! (`FREEFALL_PROVIDER`, `FREEFALL_DECIDER`, `~/.config/freefall/config.toml`)
//! stays in charge; without that, glide picks the first model whose key is
//! in the environment, which the brain inherits from glide.

use std::path::PathBuf;

/// A model provider glide offers, as Freefall for Mac lists them. A pick
/// is a Freefall spec, `vendor:model`: the provider's default model, or one
/// the user named.
#[derive(Debug, PartialEq)]
pub struct Model {
    pub name: &'static str,
    /// Freefall's vendor prefix, e.g. `openai`.
    pub vendor: &'static str,
    pub default_model: &'static str,
    /// The environment variables Freefall reads its key from, in its own
    /// order; empty when it needs no key.
    pub keys: &'static [&'static str],
    /// Where to get a key, or why none is needed, in plain words.
    pub key_hint: &'static str,
}

const OPENAI_KEYS: &[&str] = &["OPENAI_API_KEY"];
const OPENAI_DECIDER: &str = "openai:gpt-6-luna";
/// Freefall's offline heuristics: nothing leaves the computer.
const LOCAL_DECIDER: &str = "local";

/// Freefall for Mac's providers and default models, and their key names.
pub const MODELS: &[Model] = &[
    Model {
        name: "OpenAI",
        vendor: "openai",
        default_model: "gpt-6-luna",
        keys: OPENAI_KEYS,
        key_hint: "platform.openai.com/api-keys",
    },
    Model {
        name: "Anthropic",
        vendor: "anthropic",
        default_model: "claude-haiku-5-5",
        keys: &["ANTHROPIC_API_KEY", "CLAUDE_API_KEY"],
        key_hint: "console.anthropic.com/settings/keys",
    },
    Model {
        name: "Gemini",
        vendor: "gemini",
        default_model: "gemini-3.1-flash-lite",
        keys: &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        key_hint: "aistudio.google.com/apikey",
    },
    Model {
        name: "OpenRouter",
        vendor: "openrouter",
        default_model: "google/gemini-3.1-flash-lite",
        keys: &["OPENROUTER_API_KEY"],
        key_hint: "One key for many models: openrouter.ai/keys",
    },
    Model {
        name: "DeepSeek",
        vendor: "deepseek",
        default_model: "deepseek-flash",
        keys: &["DEEPSEEK_API_KEY"],
        key_hint: "platform.deepseek.com/api_keys",
    },
    Model {
        name: "Ollama (on this PC)",
        vendor: "ollama",
        default_model: "qwen2.5vl:7b",
        keys: &[],
        key_hint: "Runs on this PC with Ollama (ollama.com), no key needed",
    },
    Model {
        name: "Demo (offline, scripted)",
        vendor: "fake",
        default_model: "demo",
        keys: &[],
        key_hint: "A scripted model for a first look: no key, no network",
    },
];

impl Model {
    /// The provider of a spec, by its vendor (`openai:gpt-6-luna`).
    pub fn find(spec: &str) -> Option<&'static Model> {
        let (vendor, model) = spec.split_once(':')?;
        if model.trim().is_empty() {
            return None;
        }
        MODELS.iter().find(|provider| provider.vendor == vendor)
    }

    pub fn default_spec(&self) -> String {
        self.spec_for(self.default_model)
    }

    /// The spec for one of its models; a blank one is the default. A model
    /// typed as a whole spec of this provider (`openai:gpt-6-luna`) is taken
    /// as its model.
    pub fn spec_for(&self, model: &str) -> String {
        let model = model.trim();
        let model = model
            .strip_prefix(self.vendor)
            .and_then(|rest| rest.strip_prefix(':'))
            .unwrap_or(model);
        let model = if model.is_empty() {
            self.default_model
        } else {
            model
        };
        format!("{}:{model}", self.vendor)
    }

    /// Whether a provider served on this PC answers there: Ollama is
    /// offered only while it runs. Others need no server here.
    pub fn is_served(&self) -> bool {
        if self.vendor != "ollama" {
            return true;
        }
        OLLAMA.parse().is_ok_and(|address| {
            std::net::TcpStream::connect_timeout(&address, OLLAMA_WAIT).is_ok()
        })
    }

    /// Whether `typed` is a spec of another provider (`gemini:...` typed
    /// with OpenAI picked). Ollama's own models have a colon too
    /// (`qwen2.5vl:7b`), so only a known vendor counts.
    pub fn names_another_provider(&self, typed: &str) -> bool {
        Model::find(typed.trim()).is_some_and(|other| other != self)
    }

    /// Replays a fixed script without looking at the screen.
    pub fn is_scripted(&self) -> bool {
        is_offline(self.vendor)
    }

    pub fn can_run(&self, has_key: &impl Fn(&str) -> bool) -> bool {
        self.keys.is_empty() || self.keys.iter().any(|key| has_key(key))
    }

    /// The first provider whose key is set; without one, the demo, which
    /// always runs. Ollama is never picked for the user: it needs a server.
    pub fn first_that_can_run(has_key: &impl Fn(&str) -> bool) -> &'static Model {
        MODELS
            .iter()
            .find(|model| !model.keys.is_empty() && model.can_run(has_key))
            .or_else(|| MODELS.iter().find(|model| model.is_scripted()))
            .expect("the demo is listed")
    }
}

/// Ollama's address, as Freefall's own default for the `ollama` vendor.
const OLLAMA: &str = "127.0.0.1:11434";
const OLLAMA_WAIT: std::time::Duration = std::time::Duration::from_millis(300);

/// A planner served on this PC (Ollama).
fn is_on_this_pc(spec: &str) -> bool {
    spec.starts_with("ollama:")
}

/// Freefall's scripted models run offline (a spec, or its vendor alone).
fn is_offline(planner: &str) -> bool {
    planner == "fake" || planner.starts_with("fake:")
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
            (!freefall.sets_planner).then(|| Model::first_that_can_run(has_key).default_spec())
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
        // A planner on this PC keeps the questions about the screen here too.
        let decider = if planner.is_some_and(|spec| is_offline(spec) || is_on_this_pc(spec)) {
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
    fn a_spec_names_its_provider_and_any_of_its_models() {
        let openai = Model::find("openai:gpt-6-luna").unwrap();
        assert_eq!(openai.name, "OpenAI");
        assert_eq!(Model::find("openai:another-model"), Some(openai));
        assert_eq!(Model::find("openai:"), None);
        assert_eq!(Model::find("nosuch:model"), None);
        let openrouter = Model::find("openrouter:google/gemini-3.1-flash-lite").unwrap();
        assert_eq!(
            openrouter.spec_for(" anthropic/claude-haiku-5.5 "),
            "openrouter:anthropic/claude-haiku-5.5"
        );
        assert_eq!(openrouter.spec_for(""), openrouter.default_spec());
    }

    #[test]
    fn a_model_typed_as_a_whole_spec_is_taken_as_the_model() {
        let openai = Model::find("openai:gpt-6-luna").unwrap();
        assert_eq!(openai.spec_for(" openai:gpt-6-luna "), "openai:gpt-6-luna");
        let ollama = Model::find("ollama:qwen2.5vl:7b").unwrap();
        assert_eq!(ollama.spec_for("qwen2.5vl:7b"), "ollama:qwen2.5vl:7b");
        assert!(openai.names_another_provider("gemini:gemini-3.1-flash-lite"));
        assert!(!openai.names_another_provider("openai:gpt-6-luna"));
        assert!(!ollama.names_another_provider("qwen2.5vl:7b"));
    }

    #[test]
    fn freefalls_six_providers_and_the_demo_are_offered() {
        let vendors: Vec<_> = MODELS.iter().map(|m| m.vendor).collect();
        assert_eq!(
            vendors,
            [
                "openai",
                "anthropic",
                "gemini",
                "openrouter",
                "deepseek",
                "ollama",
                "fake"
            ]
        );
        let deepseek = Model::find("deepseek:deepseek-flash").unwrap();
        assert!(deepseek.can_run(&only(&["DEEPSEEK_API_KEY"])));
        assert!(
            Model::find("ollama:qwen2.5vl:7b")
                .unwrap()
                .can_run(&only(&[]))
        );
    }

    #[test]
    fn with_no_key_the_demo_runs_not_ollama() {
        assert!(Model::first_that_can_run(&only(&[])).is_scripted());
        assert_eq!(
            Model::first_that_can_run(&only(&["DEEPSEEK_API_KEY"])).vendor,
            "deepseek"
        );
    }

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
    fn ollama_keeps_the_screen_questions_on_this_pc() {
        let models = BrainModels::new(
            Some("ollama:qwen2.5vl:7b"),
            UNCONFIGURED,
            &only(&["OPENAI_API_KEY"]),
        );
        assert_eq!(models.decider.as_deref(), Some("local"));
    }

    #[test]
    fn the_offline_demo_never_asks_a_cloud_decider() {
        let models = BrainModels::new(Some("fake:demo"), CONFIGURED, &only(&["OPENAI_API_KEY"]));
        assert_eq!(models.decider.as_deref(), Some("local"));
    }
}
