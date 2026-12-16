//! Which models the brain uses: the planner, picked by the user, and the
//! decider, which answers quick questions about the screen.
//!
//! The brain reads keys from its environment, which it inherits from glide;
//! a model is offered only when its key is there.

/// A planner glide offers. Specs are Freefall's `vendor:model` strings.
#[derive(Debug, PartialEq)]
pub struct Model {
    pub name: &'static str,
    pub spec: &'static str,
    /// The environment variable holding its key; None needs no key.
    pub key: Option<&'static str>,
}

const OPENAI_KEY: &str = "OPENAI_API_KEY";

/// The defaults Freefall itself uses for each vendor.
pub const MODELS: &[Model] = &[
    Model {
        name: "OpenAI GPT-6 Luna",
        spec: "openai:gpt-6-luna",
        key: Some(OPENAI_KEY),
    },
    Model {
        name: "Claude Haiku 5.5",
        spec: "anthropic:claude-haiku-5-5",
        key: Some("ANTHROPIC_API_KEY"),
    },
    Model {
        name: "Gemini 3.1 Flash Lite",
        spec: "gemini:gemini-3.1-flash-lite",
        key: Some("GEMINI_API_KEY"),
    },
    Model {
        name: "OpenRouter: Gemini 3.1 Flash Lite",
        spec: "openrouter:google/gemini-3.1-flash-lite",
        key: Some("OPENROUTER_API_KEY"),
    },
    Model {
        name: "Demo (offline, scripted)",
        spec: "fake:demo",
        key: None,
    },
];

impl Model {
    pub fn find(spec: &str) -> Option<&'static Model> {
        MODELS.iter().find(|model| model.spec == spec)
    }

    pub fn can_run(&self, has_key: &impl Fn(&str) -> bool) -> bool {
        self.key.is_none_or(has_key)
    }

    /// The saved model if it can run; otherwise the first that can. The
    /// demo needs no key, so there always is one.
    pub fn choose(saved: Option<&str>, has_key: &impl Fn(&str) -> bool) -> &'static Model {
        saved
            .and_then(Model::find)
            .into_iter()
            .chain(MODELS)
            .find(|model| model.can_run(has_key))
            .unwrap_or(&MODELS[MODELS.len() - 1])
    }
}

/// The models a brain starts with.
#[derive(Debug, Clone, PartialEq)]
pub struct BrainModels {
    pub planner: String,
    pub decider: String,
}

impl BrainModels {
    /// OpenAI's Decisions API answers fastest; without its key the brain's
    /// offline heuristics answer instead of failing every question.
    pub fn new(planner: &str, has_key: &impl Fn(&str) -> bool) -> Self {
        let decider = if has_key(OPENAI_KEY) {
            "openai:gpt-6-luna"
        } else {
            "local"
        };
        Self {
            planner: planner.to_string(),
            decider: decider.to_string(),
        }
    }

    /// The `freefall serve` options that select them.
    pub fn arguments(&self) -> Vec<String> {
        vec![
            "--provider".into(),
            self.planner.clone(),
            "--decider".into(),
            self.decider.clone(),
        ]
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

    #[test]
    fn a_saved_model_with_its_key_is_kept() {
        let model = Model::choose(
            Some("anthropic:claude-haiku-5-5"),
            &only(&["ANTHROPIC_API_KEY"]),
        );
        assert_eq!(model.spec, "anthropic:claude-haiku-5-5");
    }

    #[test]
    fn without_its_key_the_first_model_that_can_run_is_chosen() {
        let model = Model::choose(
            Some("anthropic:claude-haiku-5-5"),
            &only(&["GEMINI_API_KEY"]),
        );
        assert_eq!(model.spec, "gemini:gemini-3.1-flash-lite");
    }

    #[test]
    fn with_no_keys_at_all_the_demo_runs() {
        assert_eq!(Model::choose(None, &only(&[])).spec, "fake:demo");
        assert_eq!(
            Model::choose(Some("unknown:x"), &only(&[])).spec,
            "fake:demo"
        );
    }

    #[test]
    fn the_decider_is_openai_only_with_its_key() {
        let with = BrainModels::new("fake:demo", &only(&["OPENAI_API_KEY"]));
        assert_eq!(
            with.arguments(),
            ["--provider", "fake:demo", "--decider", "openai:gpt-6-luna"]
        );
        assert_eq!(BrainModels::new("fake:demo", &only(&[])).decider, "local");
    }
}
