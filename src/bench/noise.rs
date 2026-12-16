//! Seeded background sounds mixed into the recordings, so every run hears a
//! slightly different room and two runs with one seed hear the same one.

/// SplitMix64: small, fast and fully determined by its seed.
pub struct SeededRandom {
    state: u64,
}

impl SeededRandom {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in (0, 1].
    fn unit(&mut self) -> f64 {
        ((self.next_u64() >> 11) + 1) as f64 / (1u64 << 53) as f64
    }

    /// Standard normal (Box-Muller).
    pub fn gaussian(&mut self) -> f64 {
        let radius = (-2.0 * self.unit().ln()).sqrt();
        radius * (std::f64::consts::TAU * self.unit()).cos()
    }
}

/// Quiet room noise, about -60 dBFS.
pub fn room(samples: usize, random: &mut SeededRandom) -> Vec<i16> {
    const LEVEL: f64 = 30.0;
    (0..samples)
        .map(|_| clip(random.gaussian() * LEVEL))
        .collect()
}

/// Steady low-passed noise, about -35 dBFS: a fan or hum close to the mic.
pub fn fan(samples: usize, random: &mut SeededRandom) -> Vec<i16> {
    const LEVEL: f64 = 600.0 * 4.4;
    let mut low_passed = 0.0;
    (0..samples)
        .map(|_| {
            low_passed = 0.9 * low_passed + 0.1 * random.gaussian();
            clip(low_passed * LEVEL)
        })
        .collect()
}

/// `sound` with room noise added, as the microphone would hear it.
pub fn in_room(sound: &[i16], random: &mut SeededRandom) -> Vec<i16> {
    let noise = room(sound.len(), random);
    sound
        .iter()
        .zip(noise)
        .map(|(&s, n)| clip(f64::from(s) + f64::from(n)))
        .collect()
}

fn clip(value: f64) -> i16 {
    value
        .round()
        .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::level::rms_dbfs;

    #[test]
    fn one_seed_gives_one_sequence() {
        let a = room(100, &mut SeededRandom::new(1));
        let b = room(100, &mut SeededRandom::new(1));
        let c = room(100, &mut SeededRandom::new(2));
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn room_and_fan_are_at_their_stated_levels() {
        let mut random = SeededRandom::new(1);
        let room_db = rms_dbfs(&room(16_000, &mut random));
        let fan_db = rms_dbfs(&fan(16_000, &mut random));
        assert!((-64.0..-56.0).contains(&room_db), "room {room_db}");
        assert!((-40.0..-30.0).contains(&fan_db), "fan {fan_db}");
    }

    #[test]
    fn mixing_clips_instead_of_wrapping() {
        let loud = vec![i16::MAX; 1000];
        assert!(
            in_room(&loud, &mut SeededRandom::new(1))
                .iter()
                .all(|&s| s > 0)
        );
    }
}
