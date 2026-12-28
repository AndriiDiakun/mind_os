mod architecture;
mod attention;
mod batch;
mod config;
mod context;
mod error;
mod forward;
mod layer;
mod rope;
mod scaling;

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod tests;

pub use architecture::{Activation, Architecture};
pub use config::{Config, ConfigError};
pub use context::{maximum_capacity, resolve_capacity, CapacityError, DEFAULT_CONTEXT_TOKENS};
pub use error::ModelError;
pub use scaling::RopeScaling;

pub fn kv_cache_bytes(config: &Config, capacity: usize) -> Option<u64> {
    let kv_dim = config.heads_kv.checked_mul(config.head_dim)?;
    attention::cache_bytes(config.layers, capacity, kv_dim)
}

pub fn context_memory_bytes(config: &Config, capacity: usize) -> Option<u64> {
    let per_token = context_per_token_bytes(config)?;
    let overhead = context_scratch_bytes(config)?;
    u64::try_from(capacity)
        .ok()?
        .checked_mul(per_token)?
        .checked_add(overhead)
}

fn context_per_token_bytes(config: &Config) -> Option<u64> {
    let kv = kv_cache_bytes(config, 1)?;
    let score = u64::try_from(config.heads).ok()?.checked_mul(4)?;
    kv.checked_add(score)
}

fn context_scratch_bytes(config: &Config) -> Option<u64> {
    let hidden = u64::try_from(config.hidden).ok()?;
    let q_dim = u64::try_from(config.q_dim).ok()?;
    let kv_dim = u64::try_from(config.heads_kv.checked_mul(config.head_dim)?).ok()?;
    let feed_forward = u64::try_from(config.feed_forward).ok()?;
    let head_dim = u64::try_from(config.head_dim).ok()?;
    let layers = u64::try_from(config.layers).ok()?;
    let width = hidden.max(q_dim).max(kv_dim).max(feed_forward);
    let mut floats = hidden.checked_mul(3)?;
    floats = floats.checked_add(q_dim.checked_mul(2)?)?;
    floats = floats.checked_add(kv_dim.checked_mul(2)?)?;
    floats = floats.checked_add(feed_forward.checked_mul(2)?)?;
    let half_dim = head_dim / 2;
    let mut rope_floats = half_dim.checked_mul(3)?;
    if config.sliding_window > 0 {
        rope_floats = rope_floats.checked_mul(2)?;
    }
    floats = floats.checked_add(rope_floats)?;
    let mut per_layer = hidden.checked_mul(2)?;
    if config.post_norms {
        per_layer = per_layer.checked_add(hidden.checked_mul(2)?)?;
    }
    if config.qk_norm {
        per_layer = per_layer.checked_add(head_dim.checked_mul(2)?)?;
    }
    per_layer = per_layer
        .checked_add(q_dim)?
        .checked_add(kv_dim.checked_mul(2)?)?;
    floats = floats.checked_add(per_layer.checked_mul(layers)?)?;
    let batch = u64::try_from(batch::BATCH_TOKENS).ok()?;
    let batch_per_token = hidden
        .checked_mul(2)?
        .checked_add(q_dim.checked_mul(2)?)?
        .checked_add(kv_dim.checked_mul(2)?)?
        .checked_add(width)?
        .checked_add(feed_forward.checked_mul(2)?)?;
    floats = floats.checked_add(batch.checked_mul(batch_per_token)?)?;
    let prepared_per_input = width.checked_mul(13)?.checked_add(3)?.checked_div(4)?;
    let prepared_count = batch.checked_add(1)?;
    let prepared_bytes = prepared_per_input.checked_mul(prepared_count)?;
    let prepared_headers = batch.checked_mul(128)?;
    let logits_bytes = u64::try_from(config.vocab).ok()?.checked_mul(4)?;
    floats
        .checked_mul(4)?
        .checked_add(prepared_bytes)?
        .checked_add(prepared_headers)?
        .checked_add(logits_bytes)
}

pub(crate) fn zeroed_f32(len: usize) -> Option<Vec<f32>> {
    let mut values = Vec::new();
    values.try_reserve_exact(len).ok()?;
    values.resize(len, 0.0);
    Some(values)
}

pub(crate) fn zeroed_u16(len: usize) -> Option<Vec<u16>> {
    let mut values = Vec::new();
    values.try_reserve_exact(len).ok()?;
    values.resize(len, 0);
    Some(values)
}

use alloc::string::String;
use alloc::vec::Vec;

use crate::gguf::Gguf;
use crate::quant::PreparedInput;
use crate::source::TensorSource;
use crate::tensor::Weights;

use attention::Attention;
use layer::{activate, vector, weight, Layer};
use rope::{Rope, RopeLayout};

pub struct Model<'a> {
    config: Config,
    weights: Weights<'a>,
    layers: Vec<Layer>,
    embedding: String,
    output: String,
    output_norm: Vec<f32>,
    rope: Rope,
    rope_local: Option<Rope>,
    attention: Attention,
    x: Vec<f32>,
    norm: Vec<f32>,
    query: Vec<f32>,
    key: Vec<f32>,
    value: Vec<f32>,
    attn_out: Vec<f32>,
    gate: Vec<f32>,
    up: Vec<f32>,
    prepared: PreparedInput,
    capacity: usize,
    position: usize,
    abort: Option<fn() -> bool>,
}

impl Model<'static> {
    pub fn load<S: TensorSource>(gguf: &Gguf<S>, capacity: usize) -> Result<Self, ModelError> {
        let config = Config::from_gguf(gguf)?;
        let weights = Weights::load(gguf)?;
        Self::with_weights(config, weights, capacity)
    }
}

impl<'a> Model<'a> {
    pub fn from_mapped(bytes: &'a [u8], capacity: usize) -> Result<Self, ModelError> {
        let gguf = Gguf::open(bytes)?;
        Self::from_mapped_gguf(&gguf, capacity)
    }

    pub fn from_mapped_gguf(gguf: &Gguf<&'a [u8]>, capacity: usize) -> Result<Self, ModelError> {
        let config = Config::from_gguf(gguf)?;
        let weights = Weights::from_mapped(gguf)?;
        Self::with_weights(config, weights, capacity)
    }

    fn with_weights(
        config: Config,
        weights: Weights<'a>,
        capacity: usize,
    ) -> Result<Self, ModelError> {
        if capacity == 0 {
            return Err(ModelError::Capacity(capacity));
        }

        let embedding = String::from("token_embd.weight");
        let output = if weights.has("output.weight") {
            String::from("output.weight")
        } else {
            embedding.clone()
        };
        weight(&weights, &output, config.vocab, config.hidden)?;

        let layout = config.architecture.rope_layout();
        let rope = build_rope(
            &weights,
            config.rope_theta,
            config.rope_scaling,
            config.head_dim,
            layout,
        )?;
        let rope_local = if config.sliding_window > 0 {
            Some(build_rope(
                &weights,
                config.rope_local_theta,
                config.rope_local_scaling,
                config.head_dim,
                layout,
            )?)
        } else {
            None
        };

        let mut layers = Vec::new();
        for index in 0..config.layers {
            if layers.try_reserve(1).is_err() {
                return Err(ModelError::Memory);
            }
            layers.push(Layer::load(&weights, index, &config)?);
        }
        let attention = Attention::new(
            config.layers,
            config.heads,
            config.heads_kv,
            config.head_dim,
            capacity,
        )
        .ok_or(ModelError::Memory)?;
        let kv_dim = config
            .heads_kv
            .checked_mul(config.head_dim)
            .ok_or_else(|| ModelError::Shape(String::from("attention.key_length")))?;

        Ok(Self {
            layers,
            output_norm: vector(&weights, "output_norm.weight", config.hidden)?,
            rope,
            rope_local,
            attention,
            x: zeroed_f32(config.hidden).ok_or(ModelError::Memory)?,
            norm: zeroed_f32(config.hidden).ok_or(ModelError::Memory)?,
            query: zeroed_f32(config.q_dim).ok_or(ModelError::Memory)?,
            key: zeroed_f32(kv_dim).ok_or(ModelError::Memory)?,
            value: zeroed_f32(kv_dim).ok_or(ModelError::Memory)?,
            attn_out: zeroed_f32(config.q_dim).ok_or(ModelError::Memory)?,
            gate: zeroed_f32(config.feed_forward).ok_or(ModelError::Memory)?,
            up: zeroed_f32(config.feed_forward).ok_or(ModelError::Memory)?,
            prepared: PreparedInput::default(),
            config,
            weights,
            embedding,
            output,
            capacity,
            position: 0,
            abort: None,
        })
    }

    pub fn set_abort_hook(&mut self, hook: Option<fn() -> bool>) {
        self.abort = hook;
    }

    pub fn config(&self) -> Config {
        self.config
    }

    pub fn logits_buffer(&self) -> Result<Vec<f32>, ModelError> {
        zeroed_f32(self.config.vocab).ok_or(ModelError::Memory)
    }

    pub fn position(&self) -> usize {
        self.position
    }

    pub fn reset(&mut self) {
        self.position = 0;
    }
}

fn build_rope(
    weights: &Weights<'_>,
    theta: f32,
    scaling: RopeScaling,
    head_dim: usize,
    layout: RopeLayout,
) -> Result<Rope, ModelError> {
    match scaling {
        RopeScaling::Factors => {
            let factors = vector(weights, "rope_freqs.weight", head_dim / 2)?;
            Rope::from_factors(theta, head_dim, &factors, layout)
                .ok_or_else(|| ModelError::Shape(String::from("rope_freqs.weight")))
        }
        scaling => Rope::new(theta, head_dim, scaling, layout)
            .ok_or_else(|| ModelError::Shape(String::from("rope_scaling"))),
    }
}
