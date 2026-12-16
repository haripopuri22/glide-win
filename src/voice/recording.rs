//! A push-to-talk recording in the brain's audio format: 16-bit PCM,
//! 24 kHz, mono, little endian.

use std::time::Duration;

pub const SAMPLE_RATE: u32 = 24_000;
pub const BYTES_PER_SAMPLE: usize = 2;
/// The longest push to talk the brain transcribes (its MAX_TALK_S).
pub const LONGEST_TALK: Duration = Duration::from_secs(120);

#[derive(Debug, Default)]
pub struct Recording {
    pcm: Vec<u8>,
    too_long: bool,
}

impl Recording {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add captured audio. Past `LONGEST_TALK` the rest is dropped, as the
    /// brain would drop it, and the recording says it ran too long.
    pub fn push(&mut self, pcm: &[u8]) {
        let room = bytes_for(LONGEST_TALK).saturating_sub(self.pcm.len());
        if pcm.len() > room {
            self.too_long = true;
        }
        let whole_samples = room.min(pcm.len()) / BYTES_PER_SAMPLE * BYTES_PER_SAMPLE;
        self.pcm.extend_from_slice(&pcm[..whole_samples]);
    }

    pub fn pcm(&self) -> &[u8] {
        &self.pcm
    }

    pub fn ran_too_long(&self) -> bool {
        self.too_long
    }

    pub fn duration(&self) -> Duration {
        let samples = (self.pcm.len() / BYTES_PER_SAMPLE) as u64;
        Duration::from_millis(samples * 1000 / u64::from(SAMPLE_RATE))
    }

    /// The loudest sample, from 0.0 (silence) to 1.0 (full scale).
    pub fn peak(&self) -> f32 {
        self.samples()
            .map(|sample| f32::from(sample).abs() / 32_768.0)
            .fold(0.0, f32::max)
    }

    /// The recording as a WAV file, to listen to what the microphone heard.
    pub fn to_wav(&self) -> Vec<u8> {
        let data_len = self.pcm.len() as u32;
        let byte_rate = SAMPLE_RATE * BYTES_PER_SAMPLE as u32;
        let mut wav = Vec::with_capacity(44 + self.pcm.len());
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
        wav.extend_from_slice(&byte_rate.to_le_bytes());
        wav.extend_from_slice(&(BYTES_PER_SAMPLE as u16).to_le_bytes()); // block align
        wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.extend_from_slice(&self.pcm);
        wav
    }

    fn samples(&self) -> impl Iterator<Item = i16> + '_ {
        self.pcm
            .chunks_exact(BYTES_PER_SAMPLE)
            .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
    }
}

pub fn bytes_for(duration: Duration) -> usize {
    let samples = duration.as_millis() as usize * SAMPLE_RATE as usize / 1000;
    samples * BYTES_PER_SAMPLE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(values: &[i16]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn a_second_of_audio_is_a_second_long() {
        let mut recording = Recording::new();
        recording.push(&vec![0; bytes_for(Duration::from_secs(1))]);
        assert_eq!(recording.duration(), Duration::from_secs(1));
        assert!(!recording.ran_too_long());
    }

    #[test]
    fn the_peak_is_the_loudest_sample() {
        let mut recording = Recording::new();
        recording.push(&samples(&[100, -16_384, 200]));
        assert_eq!(recording.peak(), 0.5);
        assert_eq!(Recording::new().peak(), 0.0);
    }

    #[test]
    fn past_the_longest_talk_the_rest_is_dropped() {
        let mut recording = Recording::new();
        let limit = bytes_for(LONGEST_TALK);
        recording.push(&vec![0; limit - 2]);
        assert!(!recording.ran_too_long());
        recording.push(&samples(&[1, 2, 3]));
        assert_eq!(recording.pcm().len(), limit);
        assert!(recording.ran_too_long());
    }

    #[test]
    fn only_whole_samples_are_kept() {
        let mut recording = Recording::new();
        recording.push(&[1, 2, 3]);
        assert_eq!(recording.pcm(), [1, 2]);
    }

    #[test]
    fn the_wav_header_describes_24_khz_mono_pcm16() {
        let mut recording = Recording::new();
        recording.push(&samples(&[1, 2]));
        let wav = recording.to_wav();
        assert_eq!(wav.len(), 44 + 4);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 24_000);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
        assert_eq!(&wav[44..], &samples(&[1, 2])[..]);
    }
}
