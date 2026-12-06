//! Converts device audio (any rate, any channel count) to mono at a target
//! rate by averaging channels and interpolating linearly. Good enough for
//! speech; it carries its position across calls so chunks join seamlessly.

#[derive(Debug, Clone)]
pub struct Resampler {
    channels: usize,
    /// Input samples advanced per output sample.
    step: f64,
    /// Position of the next output sample, relative to the start of the next
    /// chunk; -1.0 points at `last`.
    position: f64,
    /// The final mono sample of the previous chunk.
    last: f32,
}

impl Resampler {
    pub fn new(from_rate: u32, channels: u16, to_rate: u32) -> Self {
        Self {
            channels: usize::from(channels.max(1)),
            step: f64::from(from_rate.max(1)) / f64::from(to_rate.max(1)),
            position: 0.0,
            last: 0.0,
        }
    }

    /// Converts one chunk of interleaved samples.
    pub fn process(&mut self, interleaved: &[f32]) -> Vec<f32> {
        let mono: Vec<f32> = interleaved
            .chunks_exact(self.channels)
            .map(|frame| frame.iter().sum::<f32>() / self.channels as f32)
            .collect();
        if mono.is_empty() {
            return Vec::new();
        }

        let sample = |index: isize| -> f32 {
            if index < 0 {
                self.last
            } else {
                mono[index as usize]
            }
        };
        let mut out = Vec::with_capacity((mono.len() as f64 / self.step) as usize + 1);
        let last_index = (mono.len() - 1) as f64;
        let mut position = self.position;
        while position <= last_index {
            let floor = position.floor();
            let fraction = (position - floor) as f32;
            let a = sample(floor as isize);
            let b = sample((floor as isize + 1).min(mono.len() as isize - 1));
            out.push(a + (b - a) * fraction);
            position += self.step;
        }
        self.position = position - mono.len() as f64;
        self.last = mono[mono.len() - 1];
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_rate_mono_passes_through() {
        let mut r = Resampler::new(16_000, 1, 16_000);
        assert_eq!(r.process(&[0.1, 0.2, 0.3]), [0.1, 0.2, 0.3]);
        assert_eq!(r.process(&[0.4]), [0.4]);
    }

    #[test]
    fn stereo_is_averaged() {
        let mut r = Resampler::new(16_000, 2, 16_000);
        assert_eq!(r.process(&[0.2, 0.4, -1.0, 1.0]), [0.3, 0.0]);
    }

    #[test]
    fn downsampling_keeps_the_length_ratio_across_chunks() {
        let mut r = Resampler::new(48_000, 1, 16_000);
        let ramp: Vec<f32> = (0..4800).map(|i| i as f32).collect();
        let mut out = Vec::new();
        // Uneven chunks must give the same result as one big chunk.
        for chunk in ramp.chunks(700) {
            out.extend(r.process(chunk));
        }
        assert_eq!(out.len(), 1600);
        for (i, value) in out.iter().enumerate() {
            assert!((value - (i * 3) as f32).abs() < 1e-3, "{i}: {value}");
        }
    }

    #[test]
    fn upsampling_interpolates_between_chunks() {
        let mut r = Resampler::new(8_000, 1, 16_000);
        let mut out = r.process(&[0.0, 1.0]);
        out.extend(r.process(&[2.0, 3.0]));
        assert_eq!(out, [0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0]);
    }
}
