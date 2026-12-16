//! Offline benchmarks. Today: end-of-speech replay.
//!
//!     cargo run --release --bin glide-bench -- [--runs N] [--seed S] [--fixtures DIR]

use std::path::PathBuf;
use std::process::ExitCode;

use glide::audio::endpoint::EndpointSettings;
use glide::bench::noise::SeededRandom;
use glide::bench::replay;

struct Options {
    runs: usize,
    seed: u64,
    fixtures: PathBuf,
}

const USAGE: &str = "usage: glide-bench [--runs N] [--seed S] [--fixtures DIR]";

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        runs: 30,
        seed: 1,
        fixtures: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures"),
    };
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| format!("{flag} needs a value\n{USAGE}"))?;
        match flag.as_str() {
            "--runs" => {
                options.runs = value
                    .parse()
                    .map_err(|_| format!("--runs: not a number: {value}"))?
            }
            "--seed" => {
                options.seed = value
                    .parse()
                    .map_err(|_| format!("--seed: not a number: {value}"))?
            }
            "--fixtures" => options.fixtures = PathBuf::from(value),
            _ => return Err(format!("unknown option {flag}\n{USAGE}")),
        }
    }
    Ok(options)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_options(&args).and_then(|options| run(&options)) {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

fn run(options: &Options) -> Result<String, String> {
    let cases = replay::load_cases(&options.fixtures)?;
    let mut random = SeededRandom::new(options.seed);
    let results: Vec<_> = cases
        .iter()
        .map(|case| {
            let settings = EndpointSettings::baseline(case.sample_rate);
            replay::run_case(case, options.runs, settings, &mut random)
        })
        .collect();
    Ok(format!(
        "End-of-speech replay, energy endpoint (baseline): {} runs per audio, seed {}\n\
         ms from the last voiced 20 ms of the speech\n\n{}",
        options.runs,
        options.seed,
        replay::table(&results)
    ))
}
