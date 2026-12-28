use alloc::vec::Vec;

use super::scaling::RopeScaling;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RopeLayout {
    Pairs,
    Half,
}

pub struct Rope {
    frequencies: Vec<f32>,
    cos: Vec<f32>,
    sin: Vec<f32>,
    layout: RopeLayout,
}

impl Rope {
    pub fn new(
        theta: f32,
        head_dim: usize,
        scaling: RopeScaling,
        layout: RopeLayout,
    ) -> Option<Self> {
        let frequencies = scaling.frequencies(theta, head_dim, None)?;
        Self::with_frequencies(frequencies, layout)
    }

    pub fn from_factors(
        theta: f32,
        head_dim: usize,
        factors: &[f32],
        layout: RopeLayout,
    ) -> Option<Self> {
        let frequencies = RopeScaling::Factors.frequencies(theta, head_dim, Some(factors))?;
        Self::with_frequencies(frequencies, layout)
    }

    fn with_frequencies(frequencies: Vec<f32>, layout: RopeLayout) -> Option<Self> {
        let half = frequencies.len();
        let mut cos = Vec::new();
        cos.try_reserve_exact(half).ok()?;
        cos.resize(half, 1.0);
        let mut sin = Vec::new();
        sin.try_reserve_exact(half).ok()?;
        sin.resize(half, 0.0);
        Some(Self {
            frequencies,
            cos,
            sin,
            layout,
        })
    }

    pub fn prepare(&mut self, position: usize) {
        let base = position as f32;
        for ((cos, sin), &frequency) in self
            .cos
            .iter_mut()
            .zip(self.sin.iter_mut())
            .zip(&self.frequencies)
        {
            let angle = base * frequency;
            *cos = libm::cosf(angle);
            *sin = libm::sinf(angle);
        }
    }

    pub fn apply(&self, values: &mut [f32]) {
        let half = self.frequencies.len();
        match self.layout {
            RopeLayout::Pairs => {
                for index in 0..half {
                    let (sin, cos) = (self.sin[index], self.cos[index]);
                    let low = values[index * 2];
                    let high = values[index * 2 + 1];
                    values[index * 2] = low * cos - high * sin;
                    values[index * 2 + 1] = low * sin + high * cos;
                }
            }
            RopeLayout::Half => {
                for index in 0..half {
                    let (sin, cos) = (self.sin[index], self.cos[index]);
                    let low = values[index];
                    let high = values[index + half];
                    values[index] = low * cos - high * sin;
                    values[index + half] = low * sin + high * cos;
                }
            }
        }
    }
}

pub fn rms_norm(input: &[f32], weight: &[f32], epsilon: f32, out: &mut [f32]) {
    let mut squares = 0f64;
    for &value in input {
        squares += (value as f64) * (value as f64);
    }
    let mean = squares / input.len() as f64;
    let scale = (1.0 / libm::sqrt(mean + f64::from(epsilon))) as f32;
    for ((slot, &value), &gain) in out.iter_mut().zip(input).zip(weight) {
        *slot = value * scale * gain;
    }
}

pub fn rms_norm_in_place(values: &mut [f32], weight: &[f32], epsilon: f32) {
    let mut squares = 0f64;
    for &value in values.iter() {
        squares += (value as f64) * (value as f64);
    }
    let mean = squares / values.len() as f64;
    let scale = (1.0 / libm::sqrt(mean + f64::from(epsilon))) as f32;
    for (value, &gain) in values.iter_mut().zip(weight) {
        *value = *value * scale * gain;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn rotates_each_half_split_pair() {
        let mut rope =
            Rope::new(1_000_000.0, 8, RopeScaling::None, RopeLayout::Half).expect("rope");
        let original = [0.1f32, -0.2, 0.3, -0.4, 0.5, -0.6, 0.7, -0.8];
        let mut values = original;
        rope.prepare(3);
        rope.apply(&mut values);

        for index in 0..4 {
            let angle = 3.0f64 * 1_000_000f64.powf(-2.0 * index as f64 / 8.0);
            let (sin, cos) = (angle.sin(), angle.cos());
            let low = original[index] as f64;
            let high = original[index + 4] as f64;
            assert!((values[index] as f64 - (low * cos - high * sin)).abs() < 1e-6);
            assert!((values[index + 4] as f64 - (low * sin + high * cos)).abs() < 1e-6);
        }
    }

    #[test]
    fn rotates_each_adjacent_pair() {
        let mut rope =
            Rope::new(1_000_000.0, 8, RopeScaling::None, RopeLayout::Pairs).expect("rope");
        let original = [0.1f32, -0.2, 0.3, -0.4, 0.5, -0.6, 0.7, -0.8];
        let mut values = original;
        rope.prepare(3);
        rope.apply(&mut values);

        for index in 0..4 {
            let angle = 3.0f64 * 1_000_000f64.powf(-2.0 * index as f64 / 8.0);
            let (sin, cos) = (angle.sin(), angle.cos());
            let low = original[index * 2] as f64;
            let high = original[index * 2 + 1] as f64;
            assert!((values[index * 2] as f64 - (low * cos - high * sin)).abs() < 1e-6);
            assert!((values[index * 2 + 1] as f64 - (low * sin + high * cos)).abs() < 1e-6);
        }
    }

    #[test]
    fn prepared_angles_serve_every_head() {
        let mut rope =
            Rope::new(1_000_000.0, 8, RopeScaling::None, RopeLayout::Half).expect("rope");
        rope.prepare(5);
        let first = [0.1f32, -0.2, 0.3, -0.4, 0.5, -0.6, 0.7, -0.8];
        let second = [-0.9f32, 0.8, -0.7, 0.6, -0.5, 0.4, -0.3, 0.2];
        let (mut left, mut right) = (first, second);
        rope.apply(&mut left);
        rope.apply(&mut right);

        for index in 0..4 {
            let angle = 5.0f64 * 1_000_000f64.powf(-2.0 * index as f64 / 8.0);
            let (sin, cos) = (angle.sin(), angle.cos());
            assert!(
                (left[index] as f64 - (first[index] as f64 * cos - first[index + 4] as f64 * sin))
                    .abs()
                    < 1e-6
            );
            assert!(
                (right[index] as f64
                    - (second[index] as f64 * cos - second[index + 4] as f64 * sin))
                    .abs()
                    < 1e-6
            );
        }
    }

    #[test]
    fn position_zero_keeps_values() {
        let mut rope =
            Rope::new(1_000_000.0, 8, RopeScaling::None, RopeLayout::Half).expect("rope");
        let mut values = [0.1f32, -0.2, 0.3, -0.4, 0.5, -0.6, 0.7, -0.8];
        let original = values;
        rope.prepare(0);
        rope.apply(&mut values);
        for (found, expected) in values.iter().zip(original) {
            assert!((found - expected).abs() < 1e-7);
        }
    }

    #[test]
    fn rms_norm_scales_to_unit_root_mean_square() {
        let input = [1.0f32, 2.0, 3.0, 4.0];
        let weight = [1.0f32; 4];
        let mut out = [0f32; 4];
        rms_norm(&input, &weight, 1e-6, &mut out);

        let rms = (out.iter().map(|value| value * value).sum::<f32>() / 4.0).sqrt();
        assert!((rms - 1.0).abs() < 1e-5);
        let ratio = out[1] / out[0];
        assert!((ratio - 2.0).abs() < 1e-5);
    }

    #[test]
    fn in_place_rms_norm_matches_the_buffered_form() {
        let input = [1.0f32, -2.0, 3.0, 4.0];
        let weight = [1.0f32, 2.0, 3.0, 4.0];
        let mut expected = [0f32; 4];
        rms_norm(&input, &weight, 1e-5, &mut expected);
        let mut actual = input;
        rms_norm_in_place(&mut actual, &weight, 1e-5);
        for (found, wanted) in actual.iter().zip(expected) {
            assert!((found - wanted).abs() < 1e-7);
        }
    }

    #[test]
    fn rms_norm_applies_the_gain() {
        let input = [1.0f32, 1.0, 1.0, 1.0];
        let weight = [1.0f32, 2.0, 3.0, 4.0];
        let mut out = vec![0f32; 4];
        rms_norm(&input, &weight, 0.0, &mut out);
        for (value, gain) in out.iter().zip([1.0, 2.0, 3.0, 4.0]) {
            assert!((value - gain).abs() < 1e-5);
        }
    }

    #[test]
    fn rms_norm_stays_finite_for_extreme_values() {
        let weight = [1.0f32; 4];
        for input in [
            [1e30f32, -1e30, 1e30, -1e30],
            [f32::MAX, -f32::MAX, f32::MAX, -f32::MAX],
        ] {
            let mut out = [0f32; 4];
            rms_norm(&input, &weight, 1e-6, &mut out);
            assert!(out.iter().all(|value| value.is_finite()));
            for value in out {
                assert!((value.abs() - 1.0).abs() < 1e-4, "value {value}");
            }
            let mut in_place = input;
            rms_norm_in_place(&mut in_place, &weight, 1e-6);
            assert_eq!(in_place, out);
        }
    }
}
