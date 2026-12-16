//! What the `glide` command line asks for.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Version,
    /// Start a brain and keep it running until it is stopped.
    Brain {
        python: Option<PathBuf>,
    },
    /// Anything else goes to the Freefall Windows client unchanged.
    Client,
}

pub const BRAIN_USAGE: &str = "usage: glide brain [--python PATH\\python.exe]";

pub fn parse(args: &[String]) -> Result<Request, String> {
    match args.first().map(String::as_str) {
        Some("--version" | "-V") if args.len() == 1 => Ok(Request::Version),
        Some("brain") => parse_brain(&args[1..]),
        _ => Ok(Request::Client),
    }
}

fn parse_brain(args: &[String]) -> Result<Request, String> {
    match args {
        [] => Ok(Request::Brain { python: None }),
        [flag, path] if flag == "--python" => Ok(Request::Brain {
            python: Some(PathBuf::from(path)),
        }),
        _ => Err(BRAIN_USAGE.to_string()),
    }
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
    fn brain_takes_an_optional_python() {
        assert_eq!(parse_words(&["brain"]), Ok(Request::Brain { python: None }));
        assert_eq!(
            parse_words(&["brain", "--python", r"C:\py\python.exe"]),
            Ok(Request::Brain {
                python: Some(PathBuf::from(r"C:\py\python.exe"))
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
