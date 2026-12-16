/// Loudness reported for an empty or all-zero chunk.
pub const SILENCE_DBFS: f64 = -120.0;

const FULL_SCALE: f64 = 32768.0;

/// Root-mean-square loudness of PCM16 samples, in dB relative to full scale.
pub fn rms_dbfs(samples: &[i16]) -> f64 {
    if samples.is_empty() {
        return SILENCE_DBFS;
    }
    let sum_of_squares: f64 = samples.iter().map(|&s| f64::from(s).powi(2)).sum();
    let mean_square = sum_of_squares / samples.len() as f64;
    if mean_square <= 0.0 {
        return SILENCE_DBFS;
    }
    20.0 * (mean_square.sqrt() / FULL_SCALE).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_is_the_floor() {
        assert_eq!(rms_dbfs(&[]), SILENCE_DBFS);
        assert_eq!(rms_dbfs(&[0; 160]), SILENCE_DBFS);
    }

    #[test]
    fn full_scale_is_zero_db_and_half_is_six_below() {
        assert!(rms_dbfs(&[i16::MIN; 160]).abs() < 1e-9);
        assert!((rms_dbfs(&[16384; 160]) + 6.0206).abs() < 1e-3);
    }
}
