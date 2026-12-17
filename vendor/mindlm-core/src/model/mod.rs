mod attention;
mod batch;
mod config;
mod rope;

pub use config::{Config, ConfigError};

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use crate::gguf::{Gguf, GgufError};
use crate::quant::PreparedInput;
use crate::source::TensorSource;
use crate::tensor::{TensorError, Weights};

use attention::Attention;
use rope::{rms_norm, Rope};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ModelError {
    Config(ConfigError),
    Tensor(TensorError),
    Gguf(GgufError),
    Capacity(usize),
    Shape(String),
    Cancelled,
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config(error) => write!(f, "{error}"),
            Self::Tensor(error) => write!(f, "{error}"),
            Self::Gguf(error) => write!(f, "{error}"),
            Self::Capacity(capacity) => {
                write!(f, "the context window of {capacity} tokens is full")
            }
            Self::Shape(name) => write!(f, "invalid shape of {name}"),
            Self::Cancelled => write!(f, "the inference was cancelled"),
        }
    }
}

impl From<GgufError> for ModelError {
    fn from(error: GgufError) -> Self {
        Self::Gguf(error)
    }
}

impl From<ConfigError> for ModelError {
    fn from(error: ConfigError) -> Self {
        Self::Config(error)
    }
}

impl From<TensorError> for ModelError {
    fn from(error: TensorError) -> Self {
        Self::Tensor(error)
    }
}

struct Layer {
    attn_norm: Vec<f32>,
    ffn_norm: Vec<f32>,
    attn_q: String,
    attn_k: String,
    attn_v: String,
    attn_output: String,
    ffn_gate: String,
    ffn_up: String,
    ffn_down: String,
    attn_q_bias: Vec<f32>,
    attn_k_bias: Vec<f32>,
    attn_v_bias: Vec<f32>,
}

impl Layer {
    fn load(weights: &Weights<'_>, index: usize, config: &Config) -> Result<Self, ModelError> {
        let hidden = config.hidden;
        let kv_dim = config.kv_dim();
        let feed_forward = config.feed_forward;

        Ok(Self {
            attn_norm: vector(weights, &format!("blk.{index}.attn_norm.weight"), hidden)?,
            ffn_norm: vector(weights, &format!("blk.{index}.ffn_norm.weight"), hidden)?,
            attn_q: weight(
                weights,
                &format!("blk.{index}.attn_q.weight"),
                hidden,
                hidden,
            )?,
            attn_k: weight(
                weights,
                &format!("blk.{index}.attn_k.weight"),
                kv_dim,
                hidden,
            )?,
            attn_v: weight(
                weights,
                &format!("blk.{index}.attn_v.weight"),
                kv_dim,
                hidden,
            )?,
            attn_output: weight(
                weights,
                &format!("blk.{index}.attn_output.weight"),
                hidden,
                hidden,
            )?,
            ffn_gate: weight(
                weights,
                &format!("blk.{index}.ffn_gate.weight"),
                feed_forward,
                hidden,
            )?,
            ffn_up: weight(
                weights,
                &format!("blk.{index}.ffn_up.weight"),
                feed_forward,
                hidden,
            )?,
            ffn_down: weight(
                weights,
                &format!("blk.{index}.ffn_down.weight"),
                hidden,
                feed_forward,
            )?,
            attn_q_bias: bias(weights, &format!("blk.{index}.attn_q.bias"), hidden)?,
            attn_k_bias: bias(weights, &format!("blk.{index}.attn_k.bias"), kv_dim)?,
            attn_v_bias: bias(weights, &format!("blk.{index}.attn_v.bias"), kv_dim)?,
        })
    }
}

pub struct Model<'a> {
    config: Config,
    weights: Weights<'a>,
    layers: Vec<Layer>,
    embedding: String,
    output: String,
    output_norm: Vec<f32>,
    rope: Rope,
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

        Ok(Self {
            layers: (0..config.layers)
                .map(|index| Layer::load(&weights, index, &config))
                .collect::<Result<Vec<_>, _>>()?,
            output_norm: vector(&weights, "output_norm.weight", config.hidden)?,
            rope: Rope::new(config.rope_theta, config.head_dim),
            attention: Attention::new(
                config.layers,
                config.heads,
                config.heads_kv,
                config.head_dim,
                capacity,
            ),
            x: vec![0.0; config.hidden],
            norm: vec![0.0; config.hidden],
            query: vec![0.0; config.hidden],
            key: vec![0.0; config.kv_dim()],
            value: vec![0.0; config.kv_dim()],
            attn_out: vec![0.0; config.hidden],
            gate: vec![0.0; config.feed_forward],
            up: vec![0.0; config.feed_forward],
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

    pub fn position(&self) -> usize {
        self.position
    }

    pub fn reset(&mut self) {
        self.position = 0;
    }

    pub fn forward(&mut self, token: u32) -> Result<(), ModelError> {
        let config = self.config;
        if self.position >= self.capacity {
            return Err(ModelError::Capacity(self.capacity));
        }
        let position = self.position;
        let token = token as usize;
        if token >= config.vocab {
            return Err(ModelError::Shape(format!("token {token}")));
        }

        let weights = &self.weights;
        weights
            .get(&self.embedding)?
            .dequantize_row(token, &mut self.x)?;
        let abort = self.abort;

        for (index, layer) in self.layers.iter().enumerate() {
            if abort.is_some_and(|hook| hook()) {
                return Err(ModelError::Cancelled);
            }
            rms_norm(
                &self.x,
                &layer.attn_norm,
                config.rms_epsilon,
                &mut self.norm,
            );
            if crate::quant::prepared_active() {
                self.prepared.prepare(&self.norm);
            }
            project_prepared(
                weights,
                &layer.attn_q,
                &self.norm,
                &self.prepared,
                &mut self.query,
            )?;
            add_bias(&mut self.query, &layer.attn_q_bias);
            project_prepared(
                weights,
                &layer.attn_k,
                &self.norm,
                &self.prepared,
                &mut self.key,
            )?;
            add_bias(&mut self.key, &layer.attn_k_bias);
            project_prepared(
                weights,
                &layer.attn_v,
                &self.norm,
                &self.prepared,
                &mut self.value,
            )?;
            add_bias(&mut self.value, &layer.attn_v_bias);

            self.rope.prepare(position);
            for head in 0..config.heads {
                let start = head * config.head_dim;
                self.rope
                    .apply(&mut self.query[start..start + config.head_dim]);
            }
            for head in 0..config.heads_kv {
                let start = head * config.head_dim;
                self.rope
                    .apply(&mut self.key[start..start + config.head_dim]);
            }

            self.attention
                .store(index, position, &self.key, &self.value);
            self.attention
                .attend(index, position, &self.query, &mut self.attn_out);
            if crate::quant::prepared_active() {
                self.prepared.prepare(&self.attn_out);
            }
            project_prepared(
                weights,
                &layer.attn_output,
                &self.attn_out,
                &self.prepared,
                &mut self.norm,
            )?;
            for (value, update) in self.x.iter_mut().zip(&self.norm) {
                *value += update;
            }

            rms_norm(&self.x, &layer.ffn_norm, config.rms_epsilon, &mut self.norm);
            if crate::quant::prepared_active() {
                self.prepared.prepare(&self.norm);
            }
            project_prepared(
                weights,
                &layer.ffn_gate,
                &self.norm,
                &self.prepared,
                &mut self.gate,
            )?;
            project_prepared(
                weights,
                &layer.ffn_up,
                &self.norm,
                &self.prepared,
                &mut self.up,
            )?;
            for (gate, up) in self.gate.iter_mut().zip(&self.up) {
                *gate = silu(*gate) * up;
            }
            if crate::quant::prepared_active() {
                self.prepared.prepare(&self.gate);
            }
            project_prepared(
                weights,
                &layer.ffn_down,
                &self.gate,
                &self.prepared,
                &mut self.norm,
            )?;
            for (value, update) in self.x.iter_mut().zip(&self.norm) {
                *value += update;
            }
        }

        rms_norm(
            &self.x,
            &self.output_norm,
            config.rms_epsilon,
            &mut self.norm,
        );
        if crate::quant::prepared_active() {
            self.prepared.prepare(&self.norm);
        }

        self.position += 1;
        Ok(())
    }

    pub fn logits(&self, out: &mut [f32]) -> Result<(), ModelError> {
        if out.len() != self.config.vocab {
            return Err(ModelError::Shape(String::from("logits")));
        }
        let output = self.weights.get(&self.output)?;
        output.dot_rows_prepared(&self.norm, &self.prepared, out)?;
        Ok(())
    }
}

fn project_prepared(
    weights: &Weights<'_>,
    name: &str,
    input: &[f32],
    prepared: &PreparedInput,
    out: &mut [f32],
) -> Result<(), ModelError> {
    let tensor = weights.get(name)?;
    if tensor.row_len() != input.len() || tensor.rows() != out.len() {
        return Err(ModelError::Shape(name.to_string()));
    }
    tensor.dot_rows_prepared(input, prepared, out)?;
    Ok(())
}

fn weight(
    weights: &Weights<'_>,
    name: &str,
    rows: usize,
    columns: usize,
) -> Result<String, ModelError> {
    let tensor = weights.get(name)?;
    if tensor.rows() != rows || tensor.row_len() != columns {
        return Err(ModelError::Shape(name.to_string()));
    }
    Ok(name.to_string())
}

fn vector(weights: &Weights<'_>, name: &str, len: usize) -> Result<Vec<f32>, ModelError> {
    let tensor = weights.get(name)?;
    if tensor.elements() != len {
        return Err(ModelError::Shape(name.to_string()));
    }
    let mut values = vec![0f32; len];
    tensor.dequantize(&mut values)?;
    Ok(values)
}

fn bias(weights: &Weights<'_>, name: &str, len: usize) -> Result<Vec<f32>, ModelError> {
    if !weights.has(name) {
        return Ok(Vec::new());
    }
    vector(weights, name, len)
}

fn add_bias(out: &mut [f32], bias: &[f32]) {
    if bias.is_empty() {
        return;
    }
    for (value, &offset) in out.iter_mut().zip(bias) {
        *value += offset;
    }
}

fn silu(value: f32) -> f32 {
    value / (1.0 + libm::expf(-value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const MAGIC: u32 = 0x4655_4747;

    fn push_string(out: &mut Vec<u8>, text: &str) {
        out.extend_from_slice(&(text.len() as u64).to_le_bytes());
        out.extend_from_slice(text.as_bytes());
    }

    fn meta_string(out: &mut Vec<u8>, key: &str, value: &str) {
        push_string(out, key);
        out.extend_from_slice(&8u32.to_le_bytes());
        push_string(out, value);
    }

    fn meta_u32(out: &mut Vec<u8>, key: &str, value: u32) {
        push_string(out, key);
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&value.to_le_bytes());
    }

    fn meta_f32(out: &mut Vec<u8>, key: &str, value: f32) {
        push_string(out, key);
        out.extend_from_slice(&6u32.to_le_bytes());
        out.extend_from_slice(&value.to_le_bytes());
    }

    fn values(seed: usize, count: usize, ones: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(count * 4);
        for index in 0..count {
            let value = if ones {
                1.0
            } else {
                (((seed + index) * 37 % 17) as f32 - 8.0) * 0.01
            };
            out.extend_from_slice(&value.to_le_bytes());
        }
        out
    }

    fn model_bytes() -> Vec<u8> {
        let entries: Vec<(&str, Vec<u64>, bool)> = vec![
            ("token_embd.weight", vec![4, 8], false),
            ("output_norm.weight", vec![4], true),
            ("blk.0.attn_norm.weight", vec![4], true),
            ("blk.0.ffn_norm.weight", vec![4], true),
            ("blk.0.attn_q.weight", vec![4, 4], false),
            ("blk.0.attn_q.bias", vec![4], false),
            ("blk.0.attn_k.weight", vec![4, 2], false),
            ("blk.0.attn_k.bias", vec![2], false),
            ("blk.0.attn_v.weight", vec![4, 2], false),
            ("blk.0.attn_v.bias", vec![2], false),
            ("blk.0.attn_output.weight", vec![4, 4], false),
            ("blk.0.ffn_gate.weight", vec![4, 8], false),
            ("blk.0.ffn_up.weight", vec![4, 8], false),
            ("blk.0.ffn_down.weight", vec![8, 4], false),
        ];

        let mut data = Vec::new();
        let mut infos = Vec::new();
        for (seed, (name, dims, ones)) in entries.iter().enumerate() {
            let count = dims.iter().product::<u64>() as usize;
            let offset = data.len() as u64;
            data.extend_from_slice(&values(seed, count, *ones));
            infos.push((*name, dims.clone(), offset));
        }

        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC.to_le_bytes());
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&(infos.len() as u64).to_le_bytes());
        out.extend_from_slice(&8u64.to_le_bytes());
        meta_string(&mut out, "general.architecture", "qwen2");
        meta_u32(&mut out, "qwen2.block_count", 1);
        meta_u32(&mut out, "qwen2.embedding_length", 4);
        meta_u32(&mut out, "qwen2.feed_forward_length", 8);
        meta_u32(&mut out, "qwen2.attention.head_count", 2);
        meta_u32(&mut out, "qwen2.attention.head_count_kv", 1);
        meta_f32(&mut out, "qwen2.attention.layer_norm_rms_epsilon", 1e-6);
        meta_f32(&mut out, "qwen2.rope.freq_base", 10_000.0);
        for (name, dims, offset) in &infos {
            push_string(&mut out, name);
            out.extend_from_slice(&(dims.len() as u32).to_le_bytes());
            for dim in dims {
                out.extend_from_slice(&dim.to_le_bytes());
            }
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
        }
        while out.len() % 32 != 0 {
            out.push(0);
        }
        out.extend_from_slice(&data);
        out
    }

    fn load(bytes: &[u8], capacity: usize) -> Model<'static> {
        let gguf = Gguf::open(bytes).expect("parse");
        Model::load(&gguf, capacity).expect("load")
    }

    #[test]
    fn mapped_model_matches_the_loaded_model() {
        let bytes = model_bytes();
        let mut mapped = Model::from_mapped(&bytes, 4).expect("mapped");
        let mut owned = load(&bytes, 4);
        let vocab = mapped.config().vocab;
        mapped.forward(3).expect("mapped forward");
        owned.forward(3).expect("owned forward");
        let mut mapped_logits = vec![0f32; vocab];
        let mut owned_logits = vec![0f32; vocab];
        mapped.logits(&mut mapped_logits).expect("mapped logits");
        owned.logits(&mut owned_logits).expect("owned logits");
        for (left, right) in mapped_logits.iter().zip(&owned_logits) {
            assert!((left - right).abs() < 1e-5);
        }
    }

    #[test]
    fn abort_hook_stops_forward() {
        fn abort() -> bool {
            true
        }
        let bytes = model_bytes();
        let mut model = load(&bytes, 4);
        model.set_abort_hook(Some(abort));
        assert_eq!(model.forward(3), Err(ModelError::Cancelled));
        assert_eq!(model.forward_batch(&[3]), Err(ModelError::Cancelled));
    }

    #[test]
    fn reads_the_config() {
        let bytes = model_bytes();
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        let config = Config::from_gguf(&gguf).expect("config");
        assert_eq!(config.layers, 1);
        assert_eq!(config.hidden, 4);
        assert_eq!(config.feed_forward, 8);
        assert_eq!(config.heads, 2);
        assert_eq!(config.heads_kv, 1);
        assert_eq!(config.head_dim, 2);
        assert_eq!(config.vocab, 8);
        assert_eq!(config.kv_dim(), 2);
    }

    #[test]
    fn forward_produces_finite_logits() {
        let bytes = model_bytes();
        let mut model = load(&bytes, 4);
        let mut logits = vec![0f32; model.config().vocab];

        model.forward(3).expect("forward");
        model.logits(&mut logits).expect("logits");
        assert_eq!(model.position(), 1);
        assert!(logits.iter().all(|value| value.is_finite()));
        assert!(logits.iter().any(|value| *value != 0.0));

        model.forward(5).expect("forward");
        model.logits(&mut logits).expect("logits");
        assert_eq!(model.position(), 2);
        assert!(logits.iter().all(|value| value.is_finite()));
    }

    #[test]
    fn forward_is_deterministic_after_reset() {
        let bytes = model_bytes();
        let mut model = load(&bytes, 4);
        let mut logits = vec![0f32; model.config().vocab];

        model.forward(3).expect("forward");
        model.logits(&mut logits).expect("logits");
        let first = logits.clone();
        model.reset();
        model.forward(3).expect("forward");
        model.logits(&mut logits).expect("logits");
        assert_eq!(first, logits);
    }

    #[test]
    fn batch_forward_matches_one_token_at_a_time() {
        let bytes = model_bytes();
        let mut batch = load(&bytes, 8);
        let mut single = load(&bytes, 8);
        let mut batch_logits = vec![0f32; batch.config().vocab];
        let mut single_logits = vec![0f32; single.config().vocab];

        let tokens = [3u32, 5, 2, 6, 1];
        batch.forward_batch(&tokens).expect("batch");
        for token in tokens {
            single.forward(token).expect("single");
        }

        assert_eq!(batch.position(), single.position());
        batch.logits(&mut batch_logits).expect("logits");
        single.logits(&mut single_logits).expect("logits");
        assert_eq!(batch_logits, single_logits);
    }

    #[test]
    fn batch_forward_spans_several_chunks() {
        let bytes = model_bytes();
        let mut batch = load(&bytes, 130);
        let mut single = load(&bytes, 130);
        let mut batch_logits = vec![0f32; batch.config().vocab];
        let mut single_logits = vec![0f32; single.config().vocab];

        let tokens: Vec<u32> = (0..130).map(|index| (index % 7) as u32 + 1).collect();
        batch.forward_batch(&tokens).expect("batch");
        for &token in &tokens {
            single.forward(token).expect("single");
        }

        assert_eq!(batch.position(), single.position());
        batch.logits(&mut batch_logits).expect("logits");
        single.logits(&mut single_logits).expect("logits");
        assert_eq!(batch_logits, single_logits);
    }

    #[test]
    fn batch_forward_rejects_context_overflow() {
        let bytes = model_bytes();
        let mut model = load(&bytes, 2);
        assert_eq!(
            model.forward_batch(&[1, 2, 3]),
            Err(ModelError::Capacity(2))
        );
        assert_eq!(model.position(), 0);
        model.forward_batch(&[]).expect("empty");
        assert_eq!(model.position(), 0);
    }

    #[test]
    fn batch_forward_rejects_unknown_token() {
        let bytes = model_bytes();
        let mut model = load(&bytes, 4);
        assert_eq!(
            model.forward_batch(&[2, 8]),
            Err(ModelError::Shape(String::from("token 8")))
        );
        assert_eq!(model.position(), 0);
    }

    #[test]
    fn rejects_context_overflow() {
        let bytes = model_bytes();
        let mut model = load(&bytes, 1);

        model.forward(1).expect("first");
        assert_eq!(model.forward(1), Err(ModelError::Capacity(1)));
    }

    #[test]
    fn rejects_unknown_architecture() {
        let bytes = model_bytes();
        let mut changed = bytes.clone();
        let position = find(&changed, b"qwen2").expect("architecture");
        changed[position..position + 5].copy_from_slice(b"llama");
        let gguf = Gguf::open(changed.as_slice()).expect("parse");
        assert_eq!(
            Config::from_gguf(&gguf),
            Err(ConfigError::Architecture(String::from("llama")))
        );
    }

    fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack
            .windows(needle.len())
            .position(|window| window == needle)
    }
}
