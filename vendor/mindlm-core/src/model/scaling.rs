use alloc::vec::Vec;
use core::f64::consts::PI;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum RopeScaling {
    None,
    Llama3 {
        factor: f32,
        low_freq_factor: f32,
        high_freq_factor: f32,
        original_context: usize,
    },
    Linear {
        factor: f32,
    },
    Factors,
}

impl RopeScaling {
    pub fn frequencies(
        self,
        theta: f32,
        head_dim: usize,
        factors: Option<&[f32]>,
    ) -> Option<Vec<f32>> {
        if head_dim == 0 || !head_dim.is_multiple_of(2) || !(theta.is_finite() && theta > 1.0) {
            return None;
        }
        let half = head_dim / 2;
        let base = f64::from(theta);
        let mut out = Vec::new();
        out.try_reserve_exact(half).ok()?;
        match self {
            Self::None => {
                for index in 0..half {
                    let frequency = base_frequency(base, head_dim, index);
                    out.push(checked(frequency)?);
                }
            }
            Self::Llama3 {
                factor,
                low_freq_factor,
                high_freq_factor,
                original_context,
            } => {
                if !valid_llama3(factor, low_freq_factor, high_freq_factor, original_context) {
                    return None;
                }
                for index in 0..half {
                    let frequency = base_frequency(base, head_dim, index);
                    let scaled = llama3_frequency(
                        frequency,
                        f64::from(factor),
                        f64::from(low_freq_factor),
                        f64::from(high_freq_factor),
                        original_context,
                    );
                    out.push(checked(scaled)?);
                }
            }
            Self::Linear { factor } => {
                if !(factor.is_finite() && factor > 0.0) {
                    return None;
                }
                for index in 0..half {
                    let frequency = base_frequency(base, head_dim, index) / f64::from(factor);
                    out.push(checked(frequency)?);
                }
            }
            Self::Factors => {
                let factors = factors?;
                if factors.len() != half {
                    return None;
                }
                for (index, &factor) in factors.iter().enumerate() {
                    if !(factor.is_finite() && factor > 0.0) {
                        return None;
                    }
                    let frequency = base_frequency(base, head_dim, index) / f64::from(factor);
                    out.push(checked(frequency)?);
                }
            }
        }
        Some(out)
    }
}

pub fn valid_llama3(factor: f32, low: f32, high: f32, original_context: usize) -> bool {
    factor.is_finite()
        && factor > 0.0
        && low.is_finite()
        && low > 0.0
        && high.is_finite()
        && high > low
        && original_context > 0
}

fn base_frequency(base: f64, head_dim: usize, index: usize) -> f64 {
    libm::pow(base, -2.0 * index as f64 / head_dim as f64)
}

fn llama3_frequency(
    frequency: f64,
    factor: f64,
    low_freq_factor: f64,
    high_freq_factor: f64,
    original_context: usize,
) -> f64 {
    let original = original_context as f64;
    let wavelength = 2.0 * PI / frequency;
    let high_wavelength = original / high_freq_factor;
    let low_wavelength = original / low_freq_factor;
    if wavelength < high_wavelength {
        frequency
    } else if wavelength > low_wavelength {
        frequency / factor
    } else {
        let smooth =
            (original / wavelength - low_freq_factor) / (high_freq_factor - low_freq_factor);
        (1.0 - smooth) * frequency / factor + smooth * frequency
    }
}

fn checked(frequency: f64) -> Option<f32> {
    let value = frequency as f32;
    (value.is_finite() && value > 0.0).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_rope_matches_the_closed_form() {
        let frequencies = RopeScaling::None
            .frequencies(1_000_000.0, 8, None)
            .expect("frequencies");
        for (index, value) in frequencies.iter().enumerate() {
            let expected = 1_000_000f64.powf(-2.0 * index as f64 / 8.0);
            assert!((f64::from(*value) - expected).abs() < 1e-6);
        }
    }

    #[test]
    fn llama3_scales_low_frequencies_and_keeps_high_ones() {
        let frequencies = RopeScaling::Llama3 {
            factor: 32.0,
            low_freq_factor: 1.0,
            high_freq_factor: 4.0,
            original_context: 8192,
        }
        .frequencies(500_000.0, 64, None)
        .expect("frequencies");
        assert_eq!(frequencies.len(), 32);
        let first = 500_000f64.powf(0.0);
        assert!((f64::from(frequencies[0]) - first).abs() < 1e-6);
        let last = 500_000f64.powf(-2.0 * 31.0 / 64.0);
        assert!((f64::from(frequencies[31]) - last / 32.0).abs() < 1e-6);
    }

    #[test]
    fn stored_factors_divide_the_base_frequency() {
        let factors = [1.0f32, 2.0, 4.0, 8.0];
        let frequencies = RopeScaling::Factors
            .frequencies(10_000.0, 8, Some(&factors))
            .expect("frequencies");
        let base = RopeScaling::None
            .frequencies(10_000.0, 8, None)
            .expect("plain");
        for ((scaled, plain), factor) in frequencies.iter().zip(&base).zip(factors) {
            assert!((f64::from(*scaled) - f64::from(*plain) / f64::from(factor)).abs() < 1e-6);
        }
    }

    #[test]
    fn linear_scaling_divides_the_base_frequency() {
        let frequencies = RopeScaling::Linear { factor: 8.0 }
            .frequencies(1_000_000.0, 8, None)
            .expect("frequencies");
        let base = RopeScaling::None
            .frequencies(1_000_000.0, 8, None)
            .expect("plain");
        for (scaled, plain) in frequencies.iter().zip(&base) {
            assert!((f64::from(*scaled) - f64::from(*plain) / 8.0).abs() < 1e-7);
        }
        assert!(RopeScaling::Linear { factor: 0.0 }
            .frequencies(1_000_000.0, 8, None)
            .is_none());
        assert!(RopeScaling::Linear { factor: f32::NAN }
            .frequencies(1_000_000.0, 8, None)
            .is_none());
    }

    #[test]
    fn rejects_bad_factors_and_parameters() {
        assert!(RopeScaling::Factors
            .frequencies(10_000.0, 8, None)
            .is_none());
        assert!(RopeScaling::Factors
            .frequencies(10_000.0, 8, Some(&[1.0, 0.0, 1.0, 1.0]))
            .is_none());
        assert!(RopeScaling::Factors
            .frequencies(10_000.0, 8, Some(&[1.0, f32::NAN, 1.0, 1.0]))
            .is_none());
        assert!(RopeScaling::Llama3 {
            factor: 32.0,
            low_freq_factor: 4.0,
            high_freq_factor: 4.0,
            original_context: 8192,
        }
        .frequencies(500_000.0, 64, None)
        .is_none());
    }
}
