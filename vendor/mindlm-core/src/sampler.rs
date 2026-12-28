use alloc::vec::Vec;
use core::fmt;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SamplerError {
    Empty,
    Temperature(f32),
    TopP(f32),
    TopK(usize),
    RepeatPenalty(f32),
}

impl fmt::Display for SamplerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "logits are empty"),
            Self::Temperature(value) => {
                write!(f, "temperature {value} is not a finite non-negative number")
            }
            Self::TopP(value) => {
                write!(f, "top-p {value} is not a finite number in (0, 1]")
            }
            Self::TopK(value) => write!(f, "top-k must be at least 1, got {value}"),
            Self::RepeatPenalty(value) => {
                write!(f, "repeat penalty {value} is not a finite positive number")
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sampler {
    temperature: f32,
    top_p: Option<f32>,
    top_k: Option<usize>,
    state: u64,
    repeat_penalty: f32,
    repeat_last: usize,
}

impl Sampler {
    pub fn new(temperature: f32, top_k: Option<usize>, seed: u64) -> Result<Self, SamplerError> {
        if !(temperature.is_finite() && temperature >= 0.0) {
            return Err(SamplerError::Temperature(temperature));
        }
        if matches!(top_k, Some(0)) {
            return Err(SamplerError::TopK(0));
        }
        Ok(Self {
            temperature,
            top_p: None,
            top_k,
            state: seed | 1,
            repeat_penalty: 1.0,
            repeat_last: 0,
        })
    }

    pub fn with_top_p(mut self, top_p: f32) -> Result<Self, SamplerError> {
        if !(top_p.is_finite() && top_p > 0.0 && top_p <= 1.0) {
            return Err(SamplerError::TopP(top_p));
        }
        self.top_p = Some(top_p);
        Ok(self)
    }

    pub fn with_repeat_penalty(mut self, penalty: f32, last: usize) -> Result<Self, SamplerError> {
        if !(penalty.is_finite() && penalty > 0.0) {
            return Err(SamplerError::RepeatPenalty(penalty));
        }
        self.repeat_penalty = penalty;
        self.repeat_last = last;
        Ok(self)
    }

    pub fn repeat_window(&self) -> usize {
        self.repeat_last
    }

    pub fn greedy(&self) -> bool {
        self.temperature == 0.0 || self.top_k == Some(1)
    }

    pub fn pick_with_history(
        &mut self,
        logits: &mut [f32],
        history: &[u32],
    ) -> Result<u32, SamplerError> {
        self.penalize(logits, history);
        self.pick(logits)
    }

    fn penalize(&self, logits: &mut [f32], history: &[u32]) {
        if self.repeat_penalty == 1.0 || self.repeat_last == 0 {
            return;
        }
        let start = history.len().saturating_sub(self.repeat_last);
        let recent = &history[start..];
        for (index, &id) in recent.iter().enumerate() {
            if recent[..index].contains(&id) {
                continue;
            }
            let Some(value) = logits.get_mut(id as usize) else {
                continue;
            };
            if *value > 0.0 {
                *value /= self.repeat_penalty;
            } else {
                *value *= self.repeat_penalty;
            }
        }
    }

    pub fn pick(&mut self, logits: &[f32]) -> Result<u32, SamplerError> {
        if logits.is_empty() {
            return Err(SamplerError::Empty);
        }
        if self.greedy() {
            return argmax(logits).ok_or(SamplerError::Empty);
        }

        let mut candidates: Vec<(usize, f32)> = logits
            .iter()
            .enumerate()
            .filter(|(_, value)| value.is_finite())
            .map(|(index, &value)| (index, value))
            .collect();
        if candidates.is_empty() {
            return Err(SamplerError::Empty);
        }
        let top_p = self.top_p.filter(|top_p| *top_p < 1.0);
        if self.top_k.is_some() || top_p.is_some() {
            candidates.sort_unstable_by(|left, right| right.1.total_cmp(&left.1));
        }
        if let Some(k) = self.top_k {
            candidates.truncate(k);
        }

        let scale = 1.0 / self.temperature;
        let max = candidates
            .iter()
            .fold(f32::NEG_INFINITY, |best, (_, value)| best.max(*value));
        let mut total = 0f64;
        for (_, value) in candidates.iter_mut() {
            let weight = libm::expf((*value - max) * scale) as f64;
            *value = weight as f32;
            total += weight;
        }
        if let Some(top_p) = top_p {
            let cutoff = f64::from(top_p) * total;
            let mut kept_total = 0f64;
            let mut keep = 0usize;
            for (_, weight) in &candidates {
                kept_total += f64::from(*weight);
                keep += 1;
                if kept_total >= cutoff {
                    break;
                }
            }
            candidates.truncate(keep.max(1));
            total = kept_total;
        }

        let threshold = self.next_unit() as f64 * total;
        let mut accumulated = 0f64;
        for (index, weight) in &candidates {
            accumulated += *weight as f64;
            if accumulated >= threshold {
                return Ok(*index as u32);
            }
        }
        Ok(candidates[candidates.len() - 1].0 as u32)
    }

    fn next_unit(&mut self) -> f32 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.state >> 40) as f32) / 16_777_216.0
    }
}

fn argmax(logits: &[f32]) -> Option<u32> {
    let mut best: Option<(usize, f32)> = None;
    for (index, &value) in logits.iter().enumerate() {
        if !value.is_finite() {
            continue;
        }
        match best {
            Some((_, current)) if current >= value => {}
            _ => best = Some((index, value)),
        }
    }
    best.map(|(index, _)| index as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greedy_takes_the_largest_logit() {
        let mut sampler = Sampler::new(0.0, None, 7).expect("sampler");
        assert!(sampler.greedy());
        assert_eq!(sampler.pick(&[0.5, -1.0, 3.0, 3.0]).expect("pick"), 2);
    }

    #[test]
    fn greedy_skips_non_finite_logits() {
        let mut sampler = Sampler::new(0.0, None, 7).expect("sampler");
        assert_eq!(
            sampler
                .pick(&[f32::NAN, 1.0, f32::INFINITY, 0.5])
                .expect("pick"),
            1
        );
    }

    #[test]
    fn top_k_one_behaves_like_greedy() {
        let mut sampler = Sampler::new(0.8, Some(1), 3).expect("sampler");
        assert!(sampler.greedy());
        assert_eq!(sampler.pick(&[1.0, 2.0, 0.5]).expect("pick"), 1);
    }

    #[test]
    fn top_k_limits_the_candidates() {
        let mut sampler = Sampler::new(1.0, Some(2), 11).expect("sampler");
        let logits = [1.0, 2.0, 3.0, 4.0, 5.0];
        for _ in 0..64 {
            let picked = sampler.pick(&logits).expect("pick");
            assert!(picked == 3 || picked == 4, "picked {picked}");
        }
    }

    #[test]
    fn sampling_is_reproducible_for_one_seed() {
        let logits = [0.3, 0.1, 0.9, -0.2, 0.4];
        let mut first = Sampler::new(1.0, None, 42).expect("sampler");
        let mut second = Sampler::new(1.0, None, 42).expect("sampler");
        let left: Vec<u32> = (0..32).map(|_| first.pick(&logits).unwrap()).collect();
        let right: Vec<u32> = (0..32).map(|_| second.pick(&logits).unwrap()).collect();
        assert_eq!(left, right);
    }

    #[test]
    fn rejects_invalid_parameters() {
        assert_eq!(
            Sampler::new(-1.0, None, 0),
            Err(SamplerError::Temperature(-1.0))
        );
        assert!(matches!(
            Sampler::new(f32::NAN, None, 0),
            Err(SamplerError::Temperature(value)) if value.is_nan()
        ));
        assert_eq!(Sampler::new(1.0, Some(0), 0), Err(SamplerError::TopK(0)));
    }

    #[test]
    fn rejects_empty_logits() {
        let mut sampler = Sampler::new(0.0, None, 0).expect("sampler");
        assert_eq!(sampler.pick(&[]), Err(SamplerError::Empty));
    }

    #[test]
    fn repeat_penalty_rewrites_seen_logits() {
        let mut sampler = Sampler::new(0.0, None, 1)
            .expect("sampler")
            .with_repeat_penalty(2.0, 8)
            .expect("penalty");
        let mut logits = [3.0, 2.5];
        assert_eq!(
            sampler.pick_with_history(&mut logits, &[0]).expect("pick"),
            1
        );
        assert_eq!(logits[0], 1.5);
        assert_eq!(logits[1], 2.5);
    }

    #[test]
    fn repeat_penalty_scales_negative_logits() {
        let sampler = Sampler::new(0.0, None, 1)
            .expect("sampler")
            .with_repeat_penalty(2.0, 8)
            .expect("penalty");
        let mut logits = [-3.0, 1.0];
        sampler.penalize(&mut logits, &[0]);
        assert_eq!(logits[0], -6.0);
        assert_eq!(logits[1], 1.0);
    }

    #[test]
    fn repeat_penalty_uses_only_the_window() {
        let sampler = Sampler::new(0.0, None, 1)
            .expect("sampler")
            .with_repeat_penalty(2.0, 2)
            .expect("penalty");
        let mut logits = [3.0, 1.0];
        sampler.penalize(&mut logits, &[0, 1, 1]);
        assert_eq!(logits[0], 3.0);
        assert_eq!(logits[1], 0.5);
        let wide = Sampler::new(0.0, None, 1)
            .expect("sampler")
            .with_repeat_penalty(2.0, 3)
            .expect("penalty");
        let mut logits = [4.0, 2.0];
        wide.penalize(&mut logits, &[0, 0, 1]);
        assert_eq!(logits[0], 2.0);
        assert_eq!(logits[1], 1.0);
    }

    #[test]
    fn unit_penalty_leaves_logits_alone() {
        let sampler = Sampler::new(0.0, None, 1).expect("sampler");
        let mut logits = [3.0, -3.0];
        sampler.penalize(&mut logits, &[0, 1]);
        assert_eq!(logits, [3.0, -3.0]);
    }

    #[test]
    fn top_p_keeps_only_the_nucleus() {
        let mut sampler = Sampler::new(1.0, None, 9)
            .expect("sampler")
            .with_top_p(0.5)
            .expect("top-p");
        let logits = [10.0, 0.0, 0.0, 0.0];
        for _ in 0..64 {
            assert_eq!(sampler.pick(&logits).expect("pick"), 0);
        }
        let mut combined = Sampler::new(1.0, Some(2), 9)
            .expect("sampler")
            .with_top_p(0.99)
            .expect("top-p");
        let logits = [5.0, 4.0, 3.0, 2.0, 1.0];
        for _ in 0..64 {
            let picked = combined.pick(&logits).expect("pick");
            assert!(picked <= 1, "picked {picked}");
        }
    }

    #[test]
    fn rejects_invalid_top_p() {
        let base = Sampler::new(1.0, None, 0).expect("sampler");
        assert_eq!(base.with_top_p(0.0), Err(SamplerError::TopP(0.0)));
        assert_eq!(base.with_top_p(1.5), Err(SamplerError::TopP(1.5)));
        assert!(matches!(
            base.with_top_p(f32::NAN),
            Err(SamplerError::TopP(value)) if value.is_nan()
        ));
        assert!(base.with_top_p(1.0).is_ok());
    }

    #[test]
    fn rejects_invalid_repeat_penalty() {
        assert_eq!(
            Sampler::new(0.0, None, 0)
                .unwrap()
                .with_repeat_penalty(0.0, 8),
            Err(SamplerError::RepeatPenalty(0.0))
        );
        assert!(matches!(
            Sampler::new(0.0, None, 0)
                .unwrap()
                .with_repeat_penalty(f32::NAN, 8),
            Err(SamplerError::RepeatPenalty(value)) if value.is_nan()
        ));
    }
}
