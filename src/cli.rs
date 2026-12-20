//! What the `glide` command line asks for.

use std::path::PathBuf;

use crate::run_talk::Speech;

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Version,
    /// Start a brain and keep it running until it is stopped.
    Brain {
        python: Option<PathBuf>,
        /// A Freefall model spec, e.g. `openai:gpt-6-luna`.
        model: Option<String>,
    },
    /// Record from the microphone and report what it heard.
    Mic {
        seconds: u64,
        out: Option<PathBuf>,
    },
    /// A spoken task: the speech, then the client's own options.
    Talk {
        speech: Speech,
        client: Vec<String>,
    },
    /// Stay connected as the brain's app, for other agents: the client's
    /// own options.
    App {
        client: Vec<String>,
    },
    /// Talk with a Live model that sees the screen.
    Live {
        args: Vec<String>,
    },
    /// What is missing for glide to work here, and how to fix it.
    Doctor,
    /// Freefall's MCP server over stdio, pointed at glide's brain.
    Mcp {
        python: Option<PathBuf>,
    },
    /// Save, forget or list the model keys glide keeps.
    Key(KeyAction),
    /// Anything else goes to the Freefall Windows client unchanged.
    Client,
}

#[derive(Debug, Clone, PartialEq)]
pub enum KeyAction {
    List,
    Set(String),
    Forget(String),
}

pub const BRAIN_USAGE: &str =
    "usage: glide brain [--python PATH\\python.exe] [--model VENDOR:MODEL]";

pub const MIC_USAGE: &str = "usage: glide mic [--seconds N] [--out FILE.wav]";
const MIC_SECONDS: u64 = 3;
const MIC_LONGEST: u64 = 120;

pub const TALK_USAGE: &str = "usage: glide talk (--wav FILE.wav | --record SECONDS) [--brain URL] [--mode M] [--private APP] [--seconds N] [--mode drive --drive-consent]";

pub const APP_USAGE: &str = "usage: glide app [--brain URL] [--mode M] [--private APP]";

pub const LIVE_USAGE: &str = "usage: glide live [--model gemini-live:gemini-live-1] [--headphones] [--wav FILE.wav] [--brain URL] [--mode guide | --mode drive --drive-consent] [--private APP]";

pub const DOCTOR_USAGE: &str = "usage: glide doctor";

pub const MCP_USAGE: &str = "usage: glide mcp [--python PATH\\python.exe]";

pub const KEY_USAGE: &str =
    "usage: glide key (list | set NAME | forget NAME), e.g. glide key set OPENAI_API_KEY";

pub fn parse(args: &[String]) -> Result<Request, String> {
    match args.first().map(String::as_str) {
        Some("--version" | "-V") if args.len() == 1 => Ok(Request::Version),
        Some("brain") => parse_brain(&args[1..]),
        Some("mic") => parse_mic(&args[1..]),
        Some("talk") => parse_talk(&args[1..]),
        Some("mcp") => parse_mcp(&args[1..]),
        Some("doctor") if args.len() == 1 => Ok(Request::Doctor),
        Some("key") => parse_key(&args[1..]),
        Some("doctor") => Err(DOCTOR_USAGE.to_string()),
        Some("live") => Ok(Request::Live {
            args: args[1..].to_vec(),
        }),
        Some("app") => Ok(Request::App {
            client: args[1..].to_vec(),
        }),
        _ => Ok(Request::Client),
    }
}

fn parse_key(args: &[String]) -> Result<Request, String> {
    let action = match args {
        [list] if list == "list" => KeyAction::List,
        [set, name] if set == "set" => KeyAction::Set(name.clone()),
        [forget, name] if forget == "forget" => KeyAction::Forget(name.clone()),
        _ => return Err(KEY_USAGE.to_string()),
    };
    Ok(Request::Key(action))
}

fn parse_brain(mut args: &[String]) -> Result<Request, String> {
    let (mut python, mut model) = (None, None);
    while let [flag, value, rest @ ..] = args {
        match flag.as_str() {
            "--python" if python.is_none() => python = Some(PathBuf::from(value)),
            "--model" if model.is_none() => model = Some(value.clone()),
            _ => break,
        }
        args = rest;
    }
    if !args.is_empty() {
        return Err(BRAIN_USAGE.to_string());
    }
    Ok(Request::Brain { python, model })
}

/// Takes the speech options out; the rest is the client's to check.
fn parse_mcp(args: &[String]) -> Result<Request, String> {
    match args {
        [] => Ok(Request::Mcp { python: None }),
        [flag, path] if flag == "--python" => Ok(Request::Mcp {
            python: Some(PathBuf::from(path)),
        }),
        _ => Err(MCP_USAGE.to_string()),
    }
}

fn parse_talk(args: &[String]) -> Result<Request, String> {
    let mut speech = None;
    let mut client = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let source = match word.as_str() {
            "--wav" => words.next().map(|path| Speech::Wav(PathBuf::from(path))),
            "--record" => words
                .next()
                .and_then(|n| n.parse().ok())
                .filter(|n| (1..=MIC_LONGEST).contains(n))
                .map(|seconds| Speech::Record { seconds }),
            _ => {
                client.push(word.clone());
                continue;
            }
        };
        if speech.is_some() || source.is_none() {
            return Err(TALK_USAGE.to_string());
        }
        speech = source;
    }
    let speech = speech.ok_or(TALK_USAGE)?;
    Ok(Request::Talk { speech, client })
}

fn parse_mic(mut args: &[String]) -> Result<Request, String> {
    let (mut seconds, mut out) = (None, None);
    while let [flag, value, rest @ ..] = args {
        match flag.as_str() {
            "--seconds" if seconds.is_none() => {
                seconds = Some(
                    value
                        .parse()
                        .ok()
                        .filter(|s| (1..=MIC_LONGEST).contains(s))
                        .ok_or(MIC_USAGE)?,
                );
            }
            "--out" if out.is_none() => out = Some(PathBuf::from(value)),
            _ => break,
        }
        args = rest;
    }
    if !args.is_empty() {
        return Err(MIC_USAGE.to_string());
    }
    Ok(Request::Mic {
        seconds: seconds.unwrap_or(MIC_SECONDS),
        out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_takes_list_set_or_forget_with_a_name() {
        assert_eq!(
            parse_words(&["key", "list"]),
            Ok(Request::Key(KeyAction::List))
        );
        assert_eq!(
            parse_words(&["key", "set", "OPENAI_API_KEY"]),
            Ok(Request::Key(KeyAction::Set("OPENAI_API_KEY".into())))
        );
        assert_eq!(
            parse_words(&["key", "forget", "GEMINI_API_KEY"]),
            Ok(Request::Key(KeyAction::Forget("GEMINI_API_KEY".into())))
        );
        // Never the key itself on the command line.
        assert_eq!(
            parse_words(&["key", "set", "OPENAI_API_KEY", "sk-1"]),
            Err(KEY_USAGE.to_string())
        );
    }

    fn parse_words(words: &[&str]) -> Result<Request, String> {
        parse(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn version_alone_is_the_version() {
        assert_eq!(parse_words(&["--version"]), Ok(Request::Version));
        assert_eq!(parse_words(&["-V"]), Ok(Request::Version));
    }

    #[test]
    fn brain_takes_an_optional_python_and_model() {
        assert_eq!(
            parse_words(&["brain"]),
            Ok(Request::Brain {
                python: None,
                model: None
            })
        );
        assert_eq!(
            parse_words(&[
                "brain",
                "--model",
                "fake:demo",
                "--python",
                r"C:\py\python.exe"
            ]),
            Ok(Request::Brain {
                python: Some(PathBuf::from(r"C:\py\python.exe")),
                model: Some("fake:demo".into())
            })
        );
    }

    #[test]
    fn brain_refuses_what_it_does_not_know() {
        assert_eq!(
            parse_words(&["brain", "--port"]),
            Err(BRAIN_USAGE.to_string())
        );
        assert_eq!(
            parse_words(&["brain", "--python"]),
            Err(BRAIN_USAGE.to_string())
        );
        assert_eq!(
            parse_words(&["brain", "--model", "a", "--model", "b"]),
            Err(BRAIN_USAGE.to_string())
        );
    }

    #[test]
    fn mic_records_a_few_seconds_by_default() {
        assert_eq!(
            parse_words(&["mic"]),
            Ok(Request::Mic {
                seconds: 3,
                out: None
            })
        );
        assert_eq!(
            parse_words(&["mic", "--out", "a.wav", "--seconds", "5"]),
            Ok(Request::Mic {
                seconds: 5,
                out: Some(PathBuf::from("a.wav"))
            })
        );
    }

    #[test]
    fn mic_refuses_odd_lengths() {
        for words in [
            &["mic", "--seconds", "0"][..],
            &["mic", "--seconds", "x"],
            &["mic", "--seconds", "121"],
            &["mic", "--loud"],
        ] {
            assert_eq!(parse_words(words), Err(MIC_USAGE.to_string()), "{words:?}");
        }
    }

    #[test]
    fn talk_takes_one_speech_and_passes_the_rest_on() {
        assert_eq!(
            parse_words(&["talk", "--mode", "guide", "--wav", "a.wav"]),
            Ok(Request::Talk {
                speech: Speech::Wav(PathBuf::from("a.wav")),
                client: vec!["--mode".into(), "guide".into()]
            })
        );
        assert_eq!(
            parse_words(&["talk", "--record", "4"]),
            Ok(Request::Talk {
                speech: Speech::Record { seconds: 4 },
                client: vec![]
            })
        );
        for words in [
            &["talk"][..],
            &["talk", "--wav", "a", "--record", "2"],
            &["talk", "--record", "0"],
        ] {
            assert_eq!(parse_words(words), Err(TALK_USAGE.to_string()), "{words:?}");
        }
    }

    #[test]
    fn everything_else_goes_to_the_client() {
        assert_eq!(parse_words(&[]), Ok(Request::Client));
        assert_eq!(
            parse_words(&["--text", "open notepad"]),
            Ok(Request::Client)
        );
        assert_eq!(parse_words(&["--version", "--fake"]), Ok(Request::Client));
    }
}
