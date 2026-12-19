//! Hands-free: "Hey glide" starts a request, with no key held.
//!
//! Windows' own speech engine listens, on this computer, for the wake
//! phrase only. Nothing goes anywhere until it hears it. Then the
//! utterance it heard, "Hey glide, open Notepad", goes to the brain as a
//! push to talk would. "Hey glide" said alone waits for the next utterance,
//! the request, for a few seconds.
//!
//! The engine matches every utterance to its grammar, so the grammar also
//! holds decoys, phrases that sound like the wake phrase ("hey Clyde",
//! "okay guide"): speech that merely sounds close matches a decoy instead.
//! Only an utterance heard as the wake phrase starts anything.

use std::time::{Duration, Instant};

/// What starts a request, as the engine writes it. Only one: as a wake
/// phrase, "okay glide" also took "Okay so ..." and one of Windows' voices
/// was not heard saying it (tests/desktop/wake_probe.ps1).
pub const WAKE_PHRASES: [&str; 1] = ["hey glide"];
/// Near-sounding phrases the grammar also holds, so they are not taken for
/// the wake phrase (measured with Windows' voices: tests/desktop/wake_probe.ps1).
pub const DECOYS: [&str; 14] = [
    "okay glide",
    "hey clyde",
    "hey slide",
    "hey guide",
    "okay guide",
    "hey guys",
    "hey ride",
    "the glide",
    "a glide",
    "glider",
    "hey",
    "okay",
    "hey line",
    "hey light",
];
/// The engine's own confidence below which a wake phrase is not trusted.
/// Low: a decoy, not this floor, keeps near-sounding speech out; with
/// Windows' voices the wake phrase scored 0.63 to 0.95.
pub const LEAST_CONFIDENCE: f32 = 0.5;
/// Below this, what follows a lone wake phrase is taken for noise and the
/// wait goes on. Dictation scored Windows' voices' requests 0.26 and up.
pub const LEAST_REQUEST_CONFIDENCE: f32 = 0.2;
/// How long "Hey glide" said alone waits for the request.
pub const FOLLOW_UP: Duration = Duration::from_secs(8);
/// Decoys that are only a greeting: said alone, no request.
const GREETINGS: [&str; 2] = ["hey", "okay"];
/// What the engine writes for the speech a wildcard matched.
const WILDCARD_TEXT: &str = "...";

/// One utterance as the engine heard it.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    /// The grammar phrase it matched, lower case: a wake phrase, a decoy,
    /// or empty for speech that matched none (heard while waiting only).
    pub phrase: String,
    /// Whether speech followed the phrase in the same utterance.
    pub more: bool,
    /// The engine's confidence, 0.0 to 1.0.
    pub confidence: f32,
}

impl Heard {
    /// The engine's text for an utterance: from the wake grammar, a phrase
    /// with "..." after it when a wildcard matched more speech; from
    /// dictation, words that are no phrase of the grammar.
    pub fn from_engine(text: &str, from_wake_grammar: bool, confidence: f32) -> Self {
        if !from_wake_grammar {
            return Self {
                phrase: String::new(),
                more: true,
                confidence,
            };
        }
        let text = text.trim().to_lowercase();
        let (phrase, more) = match text.strip_suffix(WILDCARD_TEXT) {
            Some(phrase) => (phrase.trim().to_string(), true),
            None => (text, false),
        };
        Self {
            phrase,
            more,
            confidence,
        }
    }

    /// The wake phrase again (at any confidence) or a bare "hey" or
    /// "okay": nothing to do, even while a request is awaited.
    fn is_greeting(&self) -> bool {
        let phrase = self.phrase.trim();
        !self.more
            && WAKE_PHRASES
                .iter()
                .chain(GREETINGS.iter())
                .any(|greeting| phrase.eq_ignore_ascii_case(greeting))
    }

    fn is_wake(&self) -> bool {
        self.confidence >= LEAST_CONFIDENCE
            && WAKE_PHRASES
                .iter()
                .any(|wake| self.phrase.trim().eq_ignore_ascii_case(wake))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Not for glide: nothing happens.
    Ignore,
    /// The wake phrase alone: listen for any speech, the request, until
    /// `FOLLOW_UP` runs out.
    AwaitRequest,
    /// Send this utterance to the brain.
    Send,
}

#[derive(Debug, Default)]
pub struct Wake {
    awaiting_until: Option<Instant>,
}

impl Wake {
    /// What to do with an utterance heard at `now`.
    pub fn heard(&mut self, heard: &Heard, now: Instant) -> Next {
        if heard.is_wake() {
            return self.woke(heard.more, now);
        }
        if !self.is_awaiting(now) {
            self.awaiting_until = None;
            return Next::Ignore;
        }
        if heard.is_greeting() || heard.confidence < LEAST_REQUEST_CONFIDENCE {
            return Next::Ignore;
        }
        self.awaiting_until = None;
        Next::Send
    }

    /// Whether the request after a lone wake phrase may still come.
    pub fn is_awaiting(&self, now: Instant) -> bool {
        self.awaiting_until.is_some_and(|until| now < until)
    }

    /// The wake phrase: with the request, send it; alone, (again) wait.
    fn woke(&mut self, with_request: bool, now: Instant) -> Next {
        if with_request {
            self.awaiting_until = None;
            Next::Send
        } else {
            self.awaiting_until = Some(now + FOLLOW_UP);
            Next::AwaitRequest
        }
    }
}

/// 16-bit mono PCM at `from_rate` as 16-bit mono PCM at `to_rate`, by
/// linear interpolation: the engine's audio at the brain's rate. For a
/// whole utterance at once: it keeps no state, so chunk by chunk the
/// pieces would not join smoothly.
pub fn resample(pcm: &[u8], from_rate: u32, to_rate: u32) -> Vec<u8> {
    let samples: Vec<f64> = pcm
        .chunks_exact(2)
        .map(|pair| f64::from(i16::from_le_bytes([pair[0], pair[1]])))
        .collect();
    if samples.is_empty() || from_rate == 0 || from_rate == to_rate {
        return pcm[..samples.len() * 2].to_vec();
    }
    let out_len = (samples.len() as u64 * u64::from(to_rate) / u64::from(from_rate)) as usize;
    let step = f64::from(from_rate) / f64::from(to_rate);
    let last = samples.len() - 1;
    (0..out_len)
        .flat_map(|i| {
            let at = i as f64 * step;
            let below = (at.floor() as usize).min(last);
            let above = (below + 1).min(last);
            let weight = at - below as f64;
            let value = samples[below] * (1.0 - weight) + samples[above] * weight;
            (value.round() as i16).to_le_bytes()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(phrase: &str, more: bool, confidence: f32) -> Heard {
        Heard {
            phrase: phrase.into(),
            more,
            confidence,
        }
    }

    #[test]
    fn the_wake_phrase_with_a_request_is_sent() {
        let mut wake = Wake::default();
        let now = Instant::now();
        assert_eq!(wake.heard(&heard("hey glide", true, 0.95), now), Next::Send);
        assert_eq!(wake.heard(&heard("hey glide", true, 0.63), now), Next::Send);
    }

    #[test]
    fn decoys_low_confidence_and_other_speech_are_ignored() {
        let mut wake = Wake::default();
        let now = Instant::now();
        for phrase in DECOYS.iter().chain(&[""]) {
            assert_eq!(
                wake.heard(&heard(phrase, true, 0.99), now),
                Next::Ignore,
                "{phrase}"
            );
        }
        assert_eq!(
            wake.heard(&heard("hey glide", true, 0.4), now),
            Next::Ignore
        );
    }

    #[test]
    fn a_lone_wake_phrase_sends_the_next_utterance() {
        let mut wake = Wake::default();
        let now = Instant::now();
        assert_eq!(
            wake.heard(&heard("hey glide", false, 0.9), now),
            Next::AwaitRequest
        );
        let later = now + FOLLOW_UP / 2;
        assert!(wake.is_awaiting(later));
        let request = heard("", true, 0.3);
        assert_eq!(wake.heard(&request, later), Next::Send);
        assert!(!wake.is_awaiting(later));
        assert_eq!(wake.heard(&request, later), Next::Ignore);
    }

    #[test]
    fn while_waiting_noise_is_skipped_and_a_lone_wake_phrase_starts_over() {
        let mut wake = Wake::default();
        let now = Instant::now();
        wake.heard(&heard("hey glide", false, 0.9), now);
        assert_eq!(wake.heard(&heard("", true, 0.1), now), Next::Ignore);
        for greeting in ["hey", "okay"] {
            assert_eq!(wake.heard(&heard(greeting, false, 0.9), now), Next::Ignore);
        }
        assert_eq!(
            wake.heard(&heard("hey glide", false, 0.4), now),
            Next::Ignore
        );
        assert!(wake.is_awaiting(now));
        let later = now + FOLLOW_UP / 2;
        assert_eq!(
            wake.heard(&heard("hey glide", false, 0.9), later),
            Next::AwaitRequest
        );
        assert!(wake.is_awaiting(now + FOLLOW_UP));
        assert_eq!(
            wake.heard(&heard("hey glide", true, 0.9), later),
            Next::Send
        );
        assert!(!wake.is_awaiting(later));
    }

    #[test]
    fn the_wait_for_a_request_runs_out() {
        let mut wake = Wake::default();
        let now = Instant::now();
        wake.heard(&heard("hey glide", false, 0.9), now);
        assert!(!wake.is_awaiting(now + FOLLOW_UP));
        assert_eq!(
            wake.heard(&heard("", true, 0.9), now + FOLLOW_UP),
            Next::Ignore
        );
    }

    #[test]
    fn engine_text_is_read_whatever_its_case_and_spacing() {
        let heard = Heard::from_engine(" Hey Glide ... ", true, 0.9);
        assert_eq!((heard.phrase.as_str(), heard.more), ("hey glide", true));
        assert!(heard.is_wake());
        assert!(!Heard::from_engine("hey glide", true, 0.9).more);
        let dictated = Heard::from_engine("hey glide", false, 0.9);
        assert_eq!((dictated.phrase.as_str(), dictated.more), ("", true));
        assert!(!dictated.is_wake());
    }

    #[test]
    fn decoys_are_never_wake_phrases() {
        assert!(DECOYS.iter().all(|decoy| !WAKE_PHRASES.contains(decoy)));
    }

    fn pcm(values: &[i16]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn values(pcm: &[u8]) -> Vec<i16> {
        pcm.chunks_exact(2)
            .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
            .collect()
    }

    #[test]
    fn resampling_16k_to_24k_keeps_the_length_in_time_and_interpolates() {
        let out = values(&resample(&pcm(&[0, 300, 600, 900]), 16_000, 24_000));
        assert_eq!(out, [0, 200, 400, 600, 800, 900]);
    }

    #[test]
    fn resampling_keeps_audio_at_the_same_rate_and_drops_a_stray_byte() {
        assert_eq!(resample(&[1, 2, 3], 24_000, 24_000), [1, 2]);
        assert!(resample(&[], 16_000, 24_000).is_empty());
    }
}
