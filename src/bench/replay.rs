//! End-of-speech replay: how long after the last spoken word the endpoint
//! decides a request is over, and whether it cut the request short.
//!
//! Each recording gets seeded room noise and a 3 s tail, and is fed in 40 ms
//! chunks, as a client sends them. The end of speech is the end of the last
//! 20 ms frame of the clean recording louder than -40 dBFS. This is the
//! method of Freefall's `bench_speed.py --replay`, on the same recordings.

use std::path::Path;

use super::noise::{SeededRandom, fan, in_room, room};
use super::stats::percentile;
use crate::audio::endpoint::{EndpointSettings, EnergyEndpoint};
use crate::audio::level::rms_dbfs;
use crate::audio::wav;

const CHUNK_MS: usize = 40;
const TAIL_MS: usize = 3_000;
const SPEECH_FRAME_MS: usize = 20;
const SPEECH_DBFS: f64 = -40.0;
const GAP_BEFORE_COUGH_MS: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tail {
    Room,
    Fan,
}

pub struct Case {
    pub name: String,
    pub sample_rate: u32,
    /// What the microphone hears before the tail.
    pub heard: Vec<i16>,
    /// End of the request's own speech, in ms from the start.
    pub speech_end_ms: f64,
    pub tail: Tail,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    Ended {
        ms_after_speech: f64,
    },
    /// Ended before the speech did: the rest of the request is lost.
    CutOff,
    NoEnd,
}

pub struct CaseResult {
    pub name: String,
    pub outcomes: Vec<Outcome>,
}

/// The benchmark recordings in `fixtures`, plus "scroll" followed by a
/// cough and by a fan.
pub fn load_cases(fixtures: &Path) -> Result<Vec<Case>, String> {
    let bench_dir = fixtures.join("voice-bench");
    let mut cases = Vec::new();
    for name in &wav_names(&bench_dir)? {
        let recording = read_wav(&bench_dir.join(format!("{name}.wav")))?;
        cases.push(Case::spoken(name, recording, Tail::Room));
    }
    let scroll = read_wav(&bench_dir.join("scroll.wav"))?;
    let cough = read_wav(&fixtures.join("voice").join("cough.wav"))?;
    cases.push(Case::followed_by(&scroll, &cough, "scroll+cough")?);
    cases.push(Case::spoken("scroll+fan", scroll, Tail::Fan));
    Ok(cases)
}

/// Names (without `.wav`) of the WAV files in `dir`, sorted; anything else
/// there, such as a README or Thumbs.db, is not a recording.
fn wav_names(dir: &Path) -> Result<Vec<String>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.is_file() && is_wav(path))
        .filter_map(|path| path.file_stem()?.to_str().map(String::from))
        .collect();
    names.sort();
    Ok(names)
}

fn is_wav(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
}

fn read_wav(path: &Path) -> Result<wav::Wav, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    wav::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

impl Case {
    fn spoken(name: &str, recording: wav::Wav, tail: Tail) -> Self {
        Self {
            name: name.into(),
            speech_end_ms: last_voiced_ms(&recording.samples, recording.sample_rate),
            sample_rate: recording.sample_rate,
            heard: recording.samples,
            tail,
        }
    }

    fn followed_by(speech: &wav::Wav, sound: &wav::Wav, name: &str) -> Result<Self, String> {
        if speech.sample_rate != sound.sample_rate {
            return Err(format!("{name}: recordings at different sample rates"));
        }
        let gap = vec![0; samples_in(GAP_BEFORE_COUGH_MS, speech.sample_rate)];
        Ok(Self {
            name: name.into(),
            sample_rate: speech.sample_rate,
            speech_end_ms: last_voiced_ms(&speech.samples, speech.sample_rate),
            heard: [speech.samples.as_slice(), &gap, &sound.samples].concat(),
            tail: Tail::Room,
        })
    }
}

/// End of the last 20 ms frame louder than -40 dBFS, in ms.
pub fn last_voiced_ms(samples: &[i16], sample_rate: u32) -> f64 {
    let frame = samples_in(SPEECH_FRAME_MS, sample_rate);
    samples
        .chunks(frame)
        .enumerate()
        .filter(|(_, chunk)| rms_dbfs(chunk) > SPEECH_DBFS)
        .map(|(i, chunk)| ms_of(i * frame + chunk.len(), sample_rate))
        .next_back()
        .unwrap_or(0.0)
}

pub fn run_case(
    case: &Case,
    runs: usize,
    settings: EndpointSettings,
    random: &mut SeededRandom,
) -> CaseResult {
    let outcomes = (0..runs)
        .map(|_| run_once(case, settings, random))
        .collect();
    CaseResult {
        name: case.name.clone(),
        outcomes,
    }
}

fn run_once(case: &Case, settings: EndpointSettings, random: &mut SeededRandom) -> Outcome {
    let audio = heard_with_tail(case, random);
    let chunk = samples_in(CHUNK_MS, case.sample_rate);
    let mut endpoint = EnergyEndpoint::new(settings);
    let mut sent = 0;
    for piece in audio.chunks(chunk) {
        endpoint.push(piece);
        sent += piece.len();
        if endpoint.has_ended() {
            let ended_ms = ms_of(sent, case.sample_rate);
            return outcome_at(ended_ms, case.speech_end_ms);
        }
    }
    Outcome::NoEnd
}

fn heard_with_tail(case: &Case, random: &mut SeededRandom) -> Vec<i16> {
    let mut audio = in_room(&case.heard, random);
    let tail_samples = samples_in(TAIL_MS, case.sample_rate);
    audio.extend(match case.tail {
        Tail::Room => room(tail_samples, random),
        Tail::Fan => fan(tail_samples, random),
    });
    audio
}

fn outcome_at(ended_ms: f64, speech_end_ms: f64) -> Outcome {
    if ended_ms < speech_end_ms {
        Outcome::CutOff
    } else {
        Outcome::Ended {
            ms_after_speech: (ended_ms - speech_end_ms).round(),
        }
    }
}

pub fn table(results: &[CaseResult]) -> String {
    let mut rows = vec![
        "| audio | endpoint p50 / p95 | cut off early | no end within 3 s |".to_string(),
        "|---|---:|---:|---:|".to_string(),
    ];
    rows.extend(results.iter().map(table_row));
    rows.join("\n")
}

fn table_row(result: &CaseResult) -> String {
    let ended: Vec<f64> = result
        .outcomes
        .iter()
        .filter_map(|o| match o {
            Outcome::Ended { ms_after_speech } => Some(*ms_after_speech),
            _ => None,
        })
        .collect();
    let latency = match (percentile(&ended, 0.5), percentile(&ended, 0.95)) {
        (Some(p50), Some(p95)) => format!("{p50:.0} / {p95:.0}"),
        _ => "-".into(),
    };
    let runs = result.outcomes.len();
    let count = |wanted: Outcome| result.outcomes.iter().filter(|&&o| o == wanted).count();
    format!(
        "| {} | {latency} | {}/{runs} | {}/{runs} |",
        result.name,
        count(Outcome::CutOff),
        count(Outcome::NoEnd)
    )
}

fn samples_in(ms: usize, sample_rate: u32) -> usize {
    ms * sample_rate as usize / 1000
}

fn ms_of(samples: usize, sample_rate: u32) -> f64 {
    samples as f64 * 1000.0 / f64::from(sample_rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 16_000;

    fn speech_then_quiet(speech_ms: usize, quiet_ms: usize) -> Vec<i16> {
        let mut samples: Vec<i16> = (0..samples_in(speech_ms, RATE))
            .map(|i| if i % 2 == 0 { 8000 } else { -8000 })
            .collect();
        samples.extend(vec![0; samples_in(quiet_ms, RATE)]);
        samples
    }

    #[test]
    fn speech_end_is_the_last_loud_frame() {
        assert_eq!(last_voiced_ms(&speech_then_quiet(400, 300), RATE), 400.0);
        assert_eq!(last_voiced_ms(&[0; 1600], RATE), 0.0);
    }

    #[test]
    fn a_spoken_request_ends_about_one_hangover_after_the_speech() {
        let case = Case::spoken(
            "tone",
            wav::Wav {
                sample_rate: RATE,
                samples: speech_then_quiet(400, 0),
            },
            Tail::Room,
        );
        let result = run_case(
            &case,
            3,
            EndpointSettings::baseline(RATE),
            &mut SeededRandom::new(1),
        );
        for outcome in result.outcomes {
            let Outcome::Ended { ms_after_speech } = outcome else {
                panic!("{outcome:?}")
            };
            assert!(
                (500.0..=540.0).contains(&ms_after_speech),
                "{ms_after_speech}"
            );
        }
    }

    #[test]
    fn ending_before_the_speech_is_a_cut_off() {
        assert_eq!(outcome_at(900.0, 1000.0), Outcome::CutOff);
        assert_eq!(
            outcome_at(1520.0, 1000.0),
            Outcome::Ended {
                ms_after_speech: 520.0
            }
        );
    }

    #[test]
    fn the_table_counts_each_outcome() {
        let result = CaseResult {
            name: "x".into(),
            outcomes: vec![
                Outcome::Ended {
                    ms_after_speech: 500.0,
                },
                Outcome::Ended {
                    ms_after_speech: 600.0,
                },
                Outcome::CutOff,
                Outcome::NoEnd,
            ],
        };
        assert_eq!(table_row(&result), "| x | 550 / 595 | 1/4 | 1/4 |");
    }

    #[test]
    fn only_wav_files_are_recordings() {
        let dir = std::env::temp_dir().join(format!("glide-wav-names-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder.wav")).unwrap();
        for file in ["b.wav", "a.WAV", "README.md", "Thumbs.db"] {
            std::fs::write(dir.join(file), b"").unwrap();
        }
        let names = wav_names(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names.unwrap(), vec!["a", "b"]);
    }

    #[test]
    fn a_missing_folder_is_reported() {
        let error = load_cases(Path::new("no/such/folder")).err().unwrap();
        assert!(error.contains("voice-bench"));
    }
}
