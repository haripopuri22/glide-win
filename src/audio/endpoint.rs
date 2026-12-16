//! Energy endpoint: decides when a spoken request has ended, from loudness
//! alone.
//!
//! Speech opens the request once it has been louder than the room for
//! `start_ms`. The request ends after `hangover_ms` of quiet, or, with a fan
//! or hum near the microphone that never goes quiet, once a sound well below
//! the speech has held one level for `noise_escape_ms`. Speech rises and
//! falls too much from syllable to syllable to pass for that steady sound.
//!
//! This is the baseline the faster, transcript-aware endpoint is measured
//! against: `EndpointSettings::baseline` matches the energy endpoint
//! Freefall ships (see BENCHMARKS.md).

use super::level::{SILENCE_DBFS, rms_dbfs};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndpointSettings {
    pub sample_rate: u32,
    /// How far above the room's noise floor a chunk must be to count as sound.
    pub margin_db: f64,
    /// Sound quieter than this never counts, however quiet the room.
    pub min_sound_db: f64,
    pub start_ms: u32,
    pub hangover_ms: u32,
    /// Zero turns the escape from steady noise off.
    pub noise_escape_ms: u32,
    /// Steady noise must stay at least this far below the loudest speech.
    pub noise_escape_db: f64,
    /// ... and within this range of levels for the whole run.
    pub noise_steady_db: f64,
    pub max_request_ms: u32,
    pub initial_noise_db: f64,
}

impl EndpointSettings {
    pub fn baseline(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            margin_db: 12.0,
            min_sound_db: -45.0,
            start_ms: 90,
            hangover_ms: 500,
            noise_escape_ms: 750,
            noise_escape_db: 10.0,
            noise_steady_db: 6.0,
            max_request_ms: 20_000,
            initial_noise_db: -60.0,
        }
    }

    fn reaches(&self, samples: u64, ms: u32) -> bool {
        samples * 1000 >= u64::from(ms) * u64::from(self.sample_rate)
    }
}

/// How quickly the noise floor follows the room while nobody speaks.
const NOISE_FOLLOW: f64 = 0.05;

pub struct EnergyEndpoint {
    settings: EndpointSettings,
    noise_db: f64,
    phase: Phase,
}

enum Phase {
    Waiting { sound_samples: u64, peak_db: f64 },
    Listening(Request),
    Ended,
}

struct Request {
    samples: u64,
    quiet_samples: u64,
    peak_db: f64,
    steady: SteadyRun,
}

#[derive(Default)]
struct SteadyRun {
    samples: u64,
    low_db: f64,
    high_db: f64,
}

impl EnergyEndpoint {
    pub fn new(settings: EndpointSettings) -> Self {
        Self {
            noise_db: settings.initial_noise_db,
            settings,
            phase: Phase::Waiting {
                sound_samples: 0,
                peak_db: SILENCE_DBFS,
            },
        }
    }

    pub fn has_ended(&self) -> bool {
        matches!(self.phase, Phase::Ended)
    }

    /// Feed the next chunk of microphone samples.
    pub fn push(&mut self, chunk: &[i16]) {
        if chunk.is_empty() {
            return;
        }
        let db = rms_dbfs(chunk);
        let is_sound = db
            > self
                .settings
                .min_sound_db
                .max(self.noise_db + self.settings.margin_db);
        let samples = chunk.len() as u64;
        self.phase = match std::mem::replace(&mut self.phase, Phase::Ended) {
            Phase::Waiting {
                sound_samples,
                peak_db,
            } => self.wait(sound_samples, peak_db, db, is_sound, samples),
            Phase::Listening(request) => self.listen(request, db, is_sound, samples),
            Phase::Ended => Phase::Ended,
        };
    }

    fn wait(
        &mut self,
        sound_samples: u64,
        peak_db: f64,
        db: f64,
        is_sound: bool,
        samples: u64,
    ) -> Phase {
        if !is_sound {
            self.noise_db += NOISE_FOLLOW * (db - self.noise_db);
            return Phase::Waiting {
                sound_samples: 0,
                peak_db: SILENCE_DBFS,
            };
        }
        let sound_samples = sound_samples + samples;
        let peak_db = peak_db.max(db);
        if !self.settings.reaches(sound_samples, self.settings.start_ms) {
            return Phase::Waiting {
                sound_samples,
                peak_db,
            };
        }
        Phase::Listening(Request {
            samples: sound_samples,
            quiet_samples: 0,
            peak_db,
            steady: SteadyRun::default(),
        })
    }

    fn listen(&self, mut request: Request, db: f64, is_sound: bool, samples: u64) -> Phase {
        request.samples += samples;
        if is_sound {
            request.peak_db = request.peak_db.max(db);
            request.quiet_samples = 0;
            self.track_steady(&mut request, db, samples);
        } else {
            request.quiet_samples += samples;
        }
        if self.request_is_over(&request) {
            Phase::Ended
        } else {
            Phase::Listening(request)
        }
    }

    /// Silence neither extends nor breaks a steady run: the hangover covers it.
    fn track_steady(&self, request: &mut Request, db: f64, samples: u64) {
        let run = &mut request.steady;
        if db > request.peak_db - self.settings.noise_escape_db {
            run.samples = 0;
            return;
        }
        let low_db = run.low_db.min(db);
        let high_db = run.high_db.max(db);
        if run.samples > 0 && high_db - low_db <= self.settings.noise_steady_db {
            *run = SteadyRun {
                samples: run.samples + samples,
                low_db,
                high_db,
            };
        } else {
            *run = SteadyRun {
                samples,
                low_db: db,
                high_db: db,
            };
        }
    }

    fn request_is_over(&self, request: &Request) -> bool {
        let s = &self.settings;
        let escaped = s.noise_escape_ms > 0 && s.reaches(request.steady.samples, s.noise_escape_ms);
        s.reaches(request.quiet_samples, s.hangover_ms)
            || escaped
            || s.reaches(request.samples, s.max_request_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 16_000;
    const CHUNK: usize = 640; // 40 ms

    fn tone(amplitude: i16) -> Vec<i16> {
        (0..CHUNK)
            .map(|i| if i % 2 == 0 { amplitude } else { -amplitude })
            .collect()
    }

    /// Chunks needed for the endpoint to end, or None if it never did.
    fn chunks_until_end(endpoint: &mut EnergyEndpoint, chunks: &[Vec<i16>]) -> Option<usize> {
        chunks.iter().position(|chunk| {
            endpoint.push(chunk);
            endpoint.has_ended()
        })
    }

    fn baseline() -> EnergyEndpoint {
        EnergyEndpoint::new(EndpointSettings::baseline(RATE))
    }

    #[test]
    fn silence_alone_never_ends() {
        let silence = vec![tone(0); 200];
        assert_eq!(chunks_until_end(&mut baseline(), &silence), None);
    }

    #[test]
    fn speech_ends_after_the_hangover() {
        let mut chunks = vec![tone(8000); 10];
        chunks.extend(vec![tone(0); 30]);
        // 500 ms of quiet is 12.5 chunks: the 13th quiet chunk ends it.
        assert_eq!(chunks_until_end(&mut baseline(), &chunks), Some(10 + 12));
    }

    #[test]
    fn a_short_pause_does_not_end_the_request() {
        let mut chunks = vec![tone(8000); 10];
        chunks.extend(vec![tone(0); 8]); // 320 ms
        chunks.extend(vec![tone(8000); 10]);
        chunks.extend(vec![tone(0); 30]);
        assert_eq!(chunks_until_end(&mut baseline(), &chunks), Some(28 + 12));
    }

    #[test]
    fn a_click_shorter_than_start_ms_opens_nothing() {
        let mut chunks = vec![tone(8000); 2]; // 80 ms
        chunks.extend(vec![tone(0); 30]);
        assert_eq!(chunks_until_end(&mut baseline(), &chunks), None);
    }

    #[test]
    fn steady_noise_after_speech_escapes() {
        let mut chunks = vec![tone(16000); 10];
        chunks.extend(vec![tone(800); 60]); // about -32 dBFS, well under the speech
        // 750 ms of steady noise is 18.75 chunks: the 19th ends it.
        assert_eq!(chunks_until_end(&mut baseline(), &chunks), Some(10 + 18));
    }

    #[test]
    fn without_the_escape_steady_noise_keeps_it_open() {
        let settings = EndpointSettings {
            noise_escape_ms: 0,
            ..EndpointSettings::baseline(RATE)
        };
        let mut chunks = vec![tone(16000); 10];
        chunks.extend(vec![tone(800); 60]);
        assert_eq!(
            chunks_until_end(&mut EnergyEndpoint::new(settings), &chunks),
            None
        );
    }
}
