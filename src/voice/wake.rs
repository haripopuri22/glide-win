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
/// How long "Hey glide" said alone waits for the request, from when it
/// began: saying it and the silence after it take about 2 s of this.
pub const FOLLOW_UP: Duration = Duration::from_secs(10);
/// How long glide listens for a follow-up after a spoken task, once it
/// stopped speaking: "now open the second one", with no "Hey glide".
pub const AFTER_TASK: Duration = Duration::from_secs(8);
/// Greetings with no request in them, dictated while a request is awaited:
/// the wake phrase again, or a bare "hey" or "okay".
const GREETINGS: [&str; 3] = ["hey glide", "hey", "okay"];
/// What the engine writes for the speech a wildcard matched.
const WILDCARD_MARKS: [&str; 2] = ["...", "\u{2026}"];

/// One utterance as the engine heard it.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    /// What it heard, lower case, without the wildcard's mark: from the
    /// wake grammar a wake phrase or a decoy; from dictation, the words.
    pub words: String,
    /// The wake grammar matched it (dictation did not).
    pub from_wake_grammar: bool,
    /// The wake grammar's wildcard matched more speech after the phrase.
    pub more: bool,
    /// The engine's confidence, 0.0 to 1.0.
    pub confidence: f32,
}

impl Heard {
    /// The engine's text for an utterance, from the wake grammar or from
    /// dictation.
    pub fn from_engine(text: &str, from_wake_grammar: bool, confidence: f32) -> Self {
        let text = text.trim().to_lowercase();
        let wildcard = WILDCARD_MARKS
            .iter()
            .find_map(|mark| text.strip_suffix(mark))
            .filter(|_| from_wake_grammar);
        Self {
            words: wildcard.unwrap_or(&text).trim().to_string(),
            from_wake_grammar,
            more: wildcard.is_some(),
            confidence,
        }
    }

    fn is_wake(&self) -> bool {
        self.from_wake_grammar
            && self.confidence >= LEAST_CONFIDENCE
            && WAKE_PHRASES.contains(&self.words.as_str())
    }

    /// Speech that can be the request awaited after a lone wake phrase:
    /// anything said then, as dictation hears it, but noise, a greeting or
    /// a lone decoy. A grammar match with more speech ("Okay, open
    /// Notepad") is speech too; so is someone nearby talking then, which
    /// is why the wait is short.
    fn is_request(&self) -> bool {
        let speech = if self.from_wake_grammar {
            self.more
        } else {
            !GREETINGS.contains(&letters_only(&self.words).as_str())
        };
        speech && self.confidence >= LEAST_REQUEST_CONFIDENCE
    }
}

/// Words with their punctuation dropped: "Hey, glide." is "hey glide".
fn letters_only(words: &str) -> String {
    words
        .split_whitespace()
        .map(|word| {
            word.chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
        })
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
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
    /// What to do with an utterance heard at `now`. A known limit: a breath
    /// or a sound right after "Hey glide" can count as more speech, and
    /// the utterance is sent with no request in it; the brain then asks.
    pub fn heard(&mut self, heard: &Heard, now: Instant) -> Next {
        if heard.is_wake() {
            return self.woke(heard.more, now);
        }
        if self.is_awaiting(now) && heard.is_request() {
            self.awaiting_until = None;
            return Next::Send;
        }
        if !self.is_awaiting(now) {
            self.awaiting_until = None;
        }
        Next::Ignore
    }

    /// After a spoken task: the next speech is a request, as after a lone
    /// "Hey glide", for `AFTER_TASK` from `now`.
    pub fn await_follow_up(&mut self, now: Instant) {
        self.awaiting_until = Some(now + AFTER_TASK);
    }

    /// Stop waiting for a request: the one awaited was heard, if not
    /// understood.
    pub fn stop_waiting(&mut self) {
        self.awaiting_until = None;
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

    fn wake(words: &str, more: bool, confidence: f32) -> Heard {
        Heard {
            words: words.into(),
            from_wake_grammar: true,
            more,
            confidence,
        }
    }

    fn dictated(words: &str, confidence: f32) -> Heard {
        Heard::from_engine(words, false, confidence)
    }

    #[test]
    fn the_wake_phrase_with_a_request_is_sent() {
        let mut wake_logic = Wake::default();
        let now = Instant::now();
        for confidence in [0.95, 0.63] {
            let heard = wake("hey glide", true, confidence);
            assert_eq!(wake_logic.heard(&heard, now), Next::Send);
        }
    }

    #[test]
    fn decoys_low_confidence_and_other_speech_are_ignored() {
        let mut wake_logic = Wake::default();
        let now = Instant::now();
        for phrase in DECOYS {
            assert_eq!(
                wake_logic.heard(&wake(phrase, true, 0.99), now),
                Next::Ignore,
                "{phrase}"
            );
        }
        assert_eq!(
            wake_logic.heard(&wake("hey glide", true, 0.4), now),
            Next::Ignore
        );
        assert_eq!(
            wake_logic.heard(&dictated("hey glide open notepad", 0.9), now),
            Next::Ignore
        );
    }

    #[test]
    fn a_lone_wake_phrase_sends_the_next_dictated_utterance() {
        let mut wake_logic = Wake::default();
        let now = Instant::now();
        assert_eq!(
            wake_logic.heard(&wake("hey glide", false, 0.9), now),
            Next::AwaitRequest
        );
        let later = now + FOLLOW_UP / 2;
        assert!(wake_logic.is_awaiting(later));
        let request = dictated("Open Notepad.", 0.3);
        assert_eq!(wake_logic.heard(&request, later), Next::Send);
        assert!(!wake_logic.is_awaiting(later));
        assert_eq!(wake_logic.heard(&request, later), Next::Ignore);
    }

    #[test]
    fn while_waiting_noise_greetings_and_lone_decoys_are_skipped() {
        let mut wake_logic = Wake::default();
        let now = Instant::now();
        wake_logic.heard(&wake("hey glide", false, 0.9), now);
        let skipped = [
            dictated("open notepad", 0.1),
            dictated("Hey, glide.", 0.8),
            dictated("Okay!", 0.8),
            wake("hey guys", false, 0.9),
            wake("okay", true, 0.1),
            wake("hey glide", false, 0.4),
        ];
        for heard in &skipped {
            assert_eq!(wake_logic.heard(heard, now), Next::Ignore, "{heard:?}");
            assert!(wake_logic.is_awaiting(now), "{heard:?}");
        }
    }

    #[test]
    fn while_waiting_a_decoy_with_more_speech_is_the_request() {
        let mut wake_logic = Wake::default();
        let now = Instant::now();
        wake_logic.heard(&wake("hey glide", false, 0.9), now);
        assert_eq!(wake_logic.heard(&wake("okay", true, 0.6), now), Next::Send);
    }

    #[test]
    fn a_wake_phrase_while_waiting_starts_over_or_brings_the_request() {
        let mut wake_logic = Wake::default();
        let now = Instant::now();
        wake_logic.heard(&wake("hey glide", false, 0.9), now);
        let later = now + FOLLOW_UP / 2;
        assert_eq!(
            wake_logic.heard(&wake("hey glide", false, 0.9), later),
            Next::AwaitRequest
        );
        assert!(wake_logic.is_awaiting(now + FOLLOW_UP));
        assert_eq!(
            wake_logic.heard(&wake("hey glide", true, 0.9), later),
            Next::Send
        );
        assert!(!wake_logic.is_awaiting(later));
    }

    #[test]
    fn after_a_task_the_next_utterance_is_a_request_until_the_wait_ends() {
        let mut wake_logic = Wake::default();
        let now = Instant::now();
        wake_logic.await_follow_up(now);
        let follow_up = dictated("Now open the second one.", 0.4);
        assert_eq!(wake_logic.heard(&dictated("okay", 0.8), now), Next::Ignore);
        assert_eq!(
            wake_logic.heard(&follow_up, now + AFTER_TASK / 2),
            Next::Send
        );
        wake_logic.await_follow_up(now);
        assert_eq!(wake_logic.heard(&follow_up, now + AFTER_TASK), Next::Ignore);
    }

    #[test]
    fn the_wait_for_a_request_runs_out() {
        let mut wake_logic = Wake::default();
        let now = Instant::now();
        wake_logic.heard(&wake("hey glide", false, 0.9), now);
        assert!(!wake_logic.is_awaiting(now + FOLLOW_UP));
        assert_eq!(
            wake_logic.heard(&dictated("open notepad", 0.9), now + FOLLOW_UP),
            Next::Ignore
        );
    }

    #[test]
    fn engine_text_is_read_whatever_its_case_spacing_and_wildcard_mark() {
        for text in [" Hey Glide ... ", "hey glide \u{2026}"] {
            let heard = Heard::from_engine(text, true, 0.9);
            assert_eq!(
                (heard.words.as_str(), heard.more),
                ("hey glide", true),
                "{text}"
            );
            assert!(heard.is_wake());
        }
        assert!(!Heard::from_engine("hey glide", true, 0.9).more);
        let dictated = Heard::from_engine("Hey glide ...", false, 0.9);
        assert!(!dictated.more && !dictated.is_wake());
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
