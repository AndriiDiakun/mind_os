use alloc::vec;
use alloc::vec::Vec;

pub struct Rope {
    frequencies: Vec<f32>,
    cos: Vec<f32>,
    sin: Vec<f32>,
}

impl Rope {
    pub fn new(theta: f32, head_dim: usize) -> Self {
        let half = head_dim / 2;
        let frequencies = (0..half)
            .map(|index| libm::powf(theta, -2.0 * index as f32 / head_dim as f32))
            .collect();
        Self {
            cos: vec![1.0; half],
            sin: vec![0.0; half],
            frequencies,
        }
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
        for index in 0..half {
            let (sin, cos) = (self.sin[index], self.cos[index]);
            let low = values[index];
            let high = values[index + half];
            values[index] = low * cos - high * sin;
            values[index + half] = low * sin + high * cos;
        }
    }
}

pub fn rms_norm(input: &[f32], weight: &[f32], epsilon: f32, out: &mut [f32]) {
    let mut squares = 0f64;
    for &value in input {
        squares += (value as f64) * (value as f64);
    }
    let mean = squares / input.len() as f64;
    let scale = libm::sqrtf(mean as f32 + epsilon).recip();
    for ((slot, &value), &gain) in out.iter_mut().zip(input).zip(weight) {
        *slot = value * scale * gain;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn rotates_each_pair() {
        let mut rope = Rope::new(1_000_000.0, 8);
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
    fn prepared_angles_serve_every_head() {
        let mut rope = Rope::new(1_000_000.0, 8);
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
        let mut rope = Rope::new(1_000_000.0, 8);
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
    fn rms_norm_applies_the_gain() {
        let input = [1.0f32, 1.0, 1.0, 1.0];
        let weight = [1.0f32, 2.0, 3.0, 4.0];
        let mut out = vec![0f32; 4];
        rms_norm(&input, &weight, 0.0, &mut out);
        for (value, gain) in out.iter().zip([1.0, 2.0, 3.0, 4.0]) {
            assert!((value - gain).abs() < 1e-5);
        }
    }
}
