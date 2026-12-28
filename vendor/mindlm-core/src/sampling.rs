use crate::sampler::{Sampler, SamplerError};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SamplingProfile {
    pub temperature: f32,
    pub top_p: f32,
    pub top_k: Option<usize>,
    pub seed: u64,
    pub repeat_penalty: f32,
    pub repeat_last_n: usize,
}

impl SamplingProfile {
    pub const fn new(
        temperature: f32,
        top_p: f32,
        top_k: Option<usize>,
        seed: u64,
        repeat_penalty: f32,
        repeat_last_n: usize,
    ) -> Self {
        Self {
            temperature,
            top_p,
            top_k,
            seed,
            repeat_penalty,
            repeat_last_n,
        }
    }

    pub const fn bench() -> Self {
        Self::new(0.0, 1.0, None, 42, 1.0, 96)
    }

    pub fn sampler(self) -> Result<Sampler, SamplerError> {
        Sampler::new(self.temperature, self.top_k, self.seed)?.with_top_p(self.top_p)
    }
}
