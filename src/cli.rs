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
    /// Anything else goes to the Freefall Windows client unchanged.
    Client,
}

pub const BRAIN_USAGE: &str =
    "usage: glide brain [--python PATH\\python.exe] [--model VENDOR:MODEL]";

pub fn parse(args: &[String]) -> Result<Request, String> {
    match args.first().map(String::as_str) {
        Some("--version" | "-V") if args.len() == 1 => Ok(Request::Version),
        Some("brain") => parse_brain(&args[1..]),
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
    fn everything_else_goes_to_the_client() {
        assert_eq!(parse_words(&[]), Ok(Request::Client));
        assert_eq!(
            parse_words(&["--text", "open notepad"]),
            Ok(Request::Client)
        );
        assert_eq!(parse_words(&["--version", "--fake"]), Ok(Request::Client));
    }
}
