//! What the `glide` command line asks for.

use std::path::PathBuf;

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
    /// Anything else goes to the Freefall Windows client unchanged.
    Client,
}

pub const BRAIN_USAGE: &str =
    "usage: glide brain [--python PATH\\python.exe] [--model VENDOR:MODEL]";

pub const MIC_USAGE: &str = "usage: glide mic [--seconds N] [--out FILE.wav]";
const MIC_SECONDS: u64 = 3;
const MIC_LONGEST: u64 = 120;

pub fn parse(args: &[String]) -> Result<Request, String> {
    match args.first().map(String::as_str) {
        Some("--version" | "-V") if args.len() == 1 => Ok(Request::Version),
        Some("brain") => parse_brain(&args[1..]),
        Some("mic") => parse_mic(&args[1..]),
        _ => Ok(Request::Client),
    }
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
    fn everything_else_goes_to_the_client() {
        assert_eq!(parse_words(&[]), Ok(Request::Client));
        assert_eq!(
            parse_words(&["--text", "open notepad"]),
            Ok(Request::Client)
        );
        assert_eq!(parse_words(&["--version", "--fake"]), Ok(Request::Client));
    }
}
