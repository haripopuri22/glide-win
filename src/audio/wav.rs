//! Reads 16-bit mono PCM WAV files, the format of the benchmark recordings.

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub struct Wav {
    pub sample_rate: u32,
    pub samples: Vec<i16>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WavError {
    NotWav,
    Unsupported(String),
    MissingChunk(&'static str),
}

impl fmt::Display for WavError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WavError::NotWav => write!(f, "not a RIFF WAVE file"),
            WavError::Unsupported(what) => write!(f, "unsupported WAV: {what}"),
            WavError::MissingChunk(name) => write!(f, "WAV has no {name} chunk"),
        }
    }
}

impl std::error::Error for WavError {}

const PCM_FORMAT: u16 = 1;
/// The lowest rate speech is recorded at (telephone audio).
const MIN_SAMPLE_RATE: u32 = 8_000;

pub fn parse(bytes: &[u8]) -> Result<Wav, WavError> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(WavError::NotWav);
    }
    let chunks = Chunks { rest: &bytes[12..] };
    let mut sample_rate = None;
    let mut data = None;
    for (id, body) in chunks {
        match id {
            b"fmt " => sample_rate = Some(parse_format(body)?),
            b"data" => data = Some(body),
            _ => {}
        }
    }
    let sample_rate = sample_rate.ok_or(WavError::MissingChunk("fmt"))?;
    let data = data.ok_or(WavError::MissingChunk("data"))?;
    let samples = data
        .chunks_exact(2)
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    Ok(Wav {
        sample_rate,
        samples,
    })
}

fn parse_format(body: &[u8]) -> Result<u32, WavError> {
    if body.len() < 16 {
        return Err(WavError::Unsupported("short fmt chunk".into()));
    }
    let format = u16::from_le_bytes([body[0], body[1]]);
    let channels = u16::from_le_bytes([body[2], body[3]]);
    let sample_rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
    let bits = u16::from_le_bytes([body[14], body[15]]);
    if format != PCM_FORMAT || channels != 1 || bits != 16 {
        return Err(WavError::Unsupported(format!(
            "format {format}, {channels} channel(s), {bits} bits; want PCM, mono, 16 bits"
        )));
    }
    if sample_rate < MIN_SAMPLE_RATE {
        return Err(WavError::Unsupported(format!(
            "sample rate {sample_rate} Hz; want at least {MIN_SAMPLE_RATE}"
        )));
    }
    Ok(sample_rate)
}

/// The RIFF chunks after the WAVE header, as (id, body).
struct Chunks<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for Chunks<'a> {
    type Item = (&'a [u8; 4], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let header = self.rest.get(0..8)?;
        let id: &[u8; 4] = header[0..4].try_into().ok()?;
        let size = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
        let body = self.rest.get(8..8 + size)?;
        let padded = size + size % 2;
        self.rest = self.rest.get(8 + padded..).unwrap_or(&[]);
        Some((id, body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav_bytes(channels: u16, bits: u16, samples: &[i16]) -> Vec<u8> {
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut out = Vec::new();
        out.extend(b"RIFF");
        out.extend(((36 + data.len()) as u32).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend(PCM_FORMAT.to_le_bytes());
        out.extend(channels.to_le_bytes());
        out.extend(16_000u32.to_le_bytes());
        out.extend(32_000u32.to_le_bytes());
        out.extend(2u16.to_le_bytes());
        out.extend(bits.to_le_bytes());
        out.extend(b"data");
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        out
    }

    #[test]
    fn reads_mono_pcm16() {
        let wav = parse(&wav_bytes(1, 16, &[0, 1, -1, i16::MAX])).unwrap();
        assert_eq!(wav.sample_rate, 16_000);
        assert_eq!(wav.samples, vec![0, 1, -1, i16::MAX]);
    }

    #[test]
    fn refuses_stereo_and_other_depths() {
        assert!(matches!(
            parse(&wav_bytes(2, 16, &[0])),
            Err(WavError::Unsupported(_))
        ));
        assert!(matches!(
            parse(&wav_bytes(1, 8, &[0])),
            Err(WavError::Unsupported(_))
        ));
    }

    #[test]
    fn refuses_a_sample_rate_too_low_for_speech() {
        let mut bytes = wav_bytes(1, 16, &[0]);
        bytes[24..28].copy_from_slice(&0u32.to_le_bytes());
        assert!(matches!(parse(&bytes), Err(WavError::Unsupported(_))));
    }

    #[test]
    fn refuses_what_is_not_a_wav() {
        assert_eq!(parse(b"hello world, not audio"), Err(WavError::NotWav));
    }

    #[test]
    fn reads_the_committed_recordings() {
        let bytes = include_bytes!("../../tests/fixtures/voice-bench/scroll.wav");
        let wav = parse(bytes).unwrap();
        assert_eq!(wav.sample_rate, 16_000);
        assert!(wav.samples.len() > 16_000 / 2);
    }
}
