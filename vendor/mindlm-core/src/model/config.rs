use alloc::string::String;
use core::fmt;

use crate::gguf::Gguf;
use crate::source::TensorSource;

use super::architecture::{Activation, Architecture};
use super::scaling::{valid_llama3, RopeScaling};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ConfigError {
    Architecture(String),
    Missing(String),
    Shape(String),
    UnsupportedRopeScaling(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Architecture(name) => {
                write!(f, "architecture {name} is not supported\nsupported architectures:")?;
                for architecture in Architecture::ALL {
                    write!(f, "\n  {}", architecture.name())?;
                }
                Ok(())
            }
            Self::Missing(key) => write!(f, "metadata {key} is missing"),
            Self::Shape(key) => write!(f, "{key} is inconsistent with the tensor shapes"),
            Self::UnsupportedRopeScaling(kind) => {
                write!(f, "rope scaling {kind} is not supported")
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Config {
    pub architecture: Architecture,
    pub layers: usize,
    pub hidden: usize,
    pub context_length: Option<usize>,
    pub feed_forward: usize,
    pub heads: usize,
    pub heads_kv: usize,
    pub head_dim: usize,
    pub q_dim: usize,
    pub vocab: usize,
    pub rms_epsilon: f32,
    pub rope_theta: f32,
    pub rope_scaling: RopeScaling,
    pub rope_local_theta: f32,
    pub rope_local_scaling: RopeScaling,
    pub activation: Activation,
    pub embedding_scale: f32,
    pub attention_scale: f32,
    pub qk_norm: bool,
    pub post_norms: bool,
    pub sliding_window: usize,
    pub sliding_pattern: usize,
    pub attn_logit_softcapping: Option<f32>,
    pub final_logit_softcapping: Option<f32>,
}

impl Config {
    pub fn from_gguf<S: TensorSource>(gguf: &Gguf<S>) -> Result<Self, ConfigError> {
        let name = gguf
            .find_str("general.architecture")
            .ok_or_else(|| ConfigError::Missing(String::from("general.architecture")))?;
        let architecture = Architecture::from_name(name)
            .ok_or_else(|| ConfigError::Architecture(String::from(name)))?;

        let layers = integer(gguf, &architecture.key("block_count"))?;
        let hidden = integer(gguf, &architecture.key("embedding_length"))?;
        let context_key = architecture.key("context_length");
        let context_length = optional_integer(gguf, &context_key)?;
        if context_length == Some(0)
            || context_length.is_some_and(|length| length > u32::MAX as usize)
        {
            return Err(ConfigError::Shape(context_key));
        }
        let feed_forward = integer(gguf, &architecture.key("feed_forward_length"))?;
        let heads = integer(gguf, &architecture.key("attention.head_count"))?;
        let heads_kv = integer(gguf, &architecture.key("attention.head_count_kv"))?;

        if layers == 0 {
            return Err(ConfigError::Shape(architecture.key("block_count")));
        }
        if hidden == 0 {
            return Err(ConfigError::Shape(architecture.key("embedding_length")));
        }
        if feed_forward == 0 {
            return Err(ConfigError::Shape(architecture.key("feed_forward_length")));
        }
        if heads == 0 {
            return Err(ConfigError::Shape(architecture.key("attention.head_count")));
        }

        let key_length_key = architecture.key("attention.key_length");
        let head_dim = match optional_integer(gguf, &key_length_key)? {
            Some(length) => {
                if length == 0 || !length.is_multiple_of(2) {
                    return Err(ConfigError::Shape(key_length_key));
                }
                length
            }
            None => {
                if hidden % heads != 0 {
                    return Err(ConfigError::Shape(architecture.key("attention.head_count")));
                }
                let derived = hidden / heads;
                if !derived.is_multiple_of(2) {
                    return Err(ConfigError::Shape(architecture.key("embedding_length")));
                }
                derived
            }
        };
        if let Some(value_length) =
            optional_integer(gguf, &architecture.key("attention.value_length"))?
        {
            if value_length != head_dim {
                return Err(ConfigError::Shape(
                    architecture.key("attention.value_length"),
                ));
            }
        }
        if heads_kv == 0 || !heads.is_multiple_of(heads_kv) {
            return Err(ConfigError::Shape(
                architecture.key("attention.head_count_kv"),
            ));
        }
        let q_dim = heads
            .checked_mul(head_dim)
            .ok_or_else(|| ConfigError::Shape(architecture.key("attention.head_count")))?;
        heads_kv
            .checked_mul(head_dim)
            .ok_or_else(|| ConfigError::Shape(architecture.key("attention.head_count_kv")))?;
        if let Some(dimension) = optional_integer(gguf, &architecture.key("rope.dimension_count"))?
        {
            if dimension != head_dim {
                return Err(ConfigError::Shape(architecture.key("rope.dimension_count")));
            }
        }

        let rms_key = architecture.key("attention.layer_norm_rms_epsilon");
        let rms_epsilon = match optional_real(gguf, &rms_key)? {
            Some(value) => value,
            None => architecture
                .default_rms_epsilon()
                .ok_or_else(|| ConfigError::Missing(rms_key.clone()))?,
        };
        if !(rms_epsilon.is_finite() && rms_epsilon > 0.0) {
            return Err(ConfigError::Shape(rms_key));
        }

        let theta_key = architecture.key("rope.freq_base");
        let rope_theta = match optional_real(gguf, &theta_key)? {
            Some(value) => value,
            None => architecture
                .default_rope_theta()
                .ok_or_else(|| ConfigError::Missing(theta_key.clone()))?,
        };
        if !(rope_theta.is_finite() && rope_theta > 1.0) {
            return Err(ConfigError::Shape(theta_key));
        }
        let local_theta_key = architecture.key("rope.freq_base_swa");
        let rope_local_theta = match optional_real(gguf, &local_theta_key)? {
            Some(value) => value,
            None => architecture
                .default_rope_theta_swa()
                .unwrap_or(rope_theta),
        };
        if !(rope_local_theta.is_finite() && rope_local_theta > 1.0) {
            return Err(ConfigError::Shape(local_theta_key));
        }

        let global_scaling = rope_scaling(gguf, architecture, head_dim)?;
        let rope_local_scaling = if architecture == Architecture::Gemma3 {
            RopeScaling::None
        } else {
            global_scaling
        };

        let sliding_key = architecture.key("attention.sliding_window");
        let sliding_window = optional_integer(gguf, &sliding_key)?.unwrap_or(0);
        let sliding_pattern = if sliding_window == 0 {
            0
        } else {
            let pattern_key = architecture.key("attention.sliding_window_pattern");
            optional_integer(gguf, &pattern_key)?
                .unwrap_or_else(|| architecture.default_sliding_pattern())
        };

        let attention_scale_key = architecture.key("attention.scale");
        let attention_scale = match optional_real(gguf, &attention_scale_key)? {
            Some(value) => {
                if !(value.is_finite() && value > 0.0) {
                    return Err(ConfigError::Shape(attention_scale_key));
                }
                value
            }
            None => libm::sqrtf(head_dim as f32).recip(),
        };

        let embedding = gguf
            .tensor("token_embd.weight")
            .ok_or_else(|| ConfigError::Missing(String::from("token_embd.weight")))?;
        let dims = embedding.dimensions();
        if dims.len() != 2 || dims[0] != hidden as u64 {
            return Err(ConfigError::Shape(String::from("token_embd.weight")));
        }
        let vocab = usize::try_from(dims[1])
            .map_err(|_| ConfigError::Shape(String::from("token_embd.weight")))?;
        if vocab == 0 {
            return Err(ConfigError::Shape(String::from("token_embd.weight")));
        }

        Ok(Self {
            architecture,
            layers,
            hidden,
            context_length,
            feed_forward,
            heads,
            heads_kv,
            head_dim,
            q_dim,
            vocab,
            rms_epsilon,
            rope_theta,
            rope_scaling: global_scaling,
            rope_local_theta,
            rope_local_scaling,
            activation: architecture.activation(),
            embedding_scale: architecture.embedding_scale(hidden),
            attention_scale,
            qk_norm: architecture.qk_norm(),
            post_norms: architecture.post_norms(),
            sliding_window,
            sliding_pattern,
            attn_logit_softcapping: optional_softcap(
                gguf,
                architecture,
                "attn_logit_softcapping",
            )?,
            final_logit_softcapping: optional_softcap(
                gguf,
                architecture,
                "final_logit_softcapping",
            )?,
        })
    }

    pub fn kv_dim(&self) -> usize {
        self.heads_kv * self.head_dim
    }

    pub fn layer_is_sliding(&self, layer: usize) -> bool {
        if self.sliding_window == 0 {
            return false;
        }
        if self.sliding_pattern == 0 {
            return true;
        }
        layer % self.sliding_pattern + 1 < self.sliding_pattern
    }

    pub fn layer_window(&self, layer: usize) -> usize {
        if self.layer_is_sliding(layer) {
            self.sliding_window
        } else {
            0
        }
    }
}

fn rope_scaling<S: TensorSource>(
    gguf: &Gguf<S>,
    architecture: Architecture,
    head_dim: usize,
) -> Result<RopeScaling, ConfigError> {
    let kind_key = architecture.key("rope.scaling.type");
    if let Some(kind) = gguf.find_str(&kind_key) {
        if kind == "llama3" {
            let factor = real(gguf, &architecture.key("rope.scaling.factor"))?;
            let low = real(gguf, &architecture.key("rope.scaling.low_freq_factor"))?;
            let high = real(gguf, &architecture.key("rope.scaling.high_freq_factor"))?;
            let original_context = integer(
                gguf,
                &architecture.key("rope.scaling.original_context_length"),
            )?;
            if !valid_llama3(factor, low, high, original_context) {
                return Err(ConfigError::Shape(kind_key));
            }
            return Ok(RopeScaling::Llama3 {
                factor,
                low_freq_factor: low,
                high_freq_factor: high,
                original_context,
            });
        }
        if kind == "linear" {
            let factor_key = architecture.key("rope.scaling.factor");
            let factor = real(gguf, &factor_key)?;
            if !(factor.is_finite() && factor > 0.0) {
                return Err(ConfigError::Shape(factor_key));
            }
            return Ok(RopeScaling::Linear { factor });
        }
        if kind == "none" {
            return Ok(RopeScaling::None);
        }
        return Err(ConfigError::UnsupportedRopeScaling(String::from(kind)));
    }
    if let Some(tensor) = gguf.tensor("rope_freqs.weight") {
        let dims = tensor.dimensions();
        if dims.len() != 1 || dims[0] != (head_dim / 2) as u64 {
            return Err(ConfigError::Shape(String::from("rope_freqs.weight")));
        }
        return Ok(RopeScaling::Factors);
    }
    Ok(architecture.default_rope_scaling().unwrap_or(RopeScaling::None))
}

fn optional_softcap<S: TensorSource>(
    gguf: &Gguf<S>,
    architecture: Architecture,
    suffix: &str,
) -> Result<Option<f32>, ConfigError> {
    let key = architecture.key(suffix);
    match optional_real(gguf, &key)? {
        None => Ok(None),
        Some(value) => {
            if value == 0.0 {
                Ok(None)
            } else if value.is_finite() && value > 0.0 {
                Ok(Some(value))
            } else {
                Err(ConfigError::Shape(key))
            }
        }
    }
}

fn integer<S: TensorSource>(gguf: &Gguf<S>, key: &str) -> Result<usize, ConfigError> {
    let value = gguf
        .find_u64(key)
        .ok_or_else(|| ConfigError::Missing(String::from(key)))?;
    usize::try_from(value).map_err(|_| ConfigError::Shape(String::from(key)))
}

fn optional_integer<S: TensorSource>(
    gguf: &Gguf<S>,
    key: &str,
) -> Result<Option<usize>, ConfigError> {
    match gguf.find_u64(key) {
        Some(value) => usize::try_from(value)
            .map(Some)
            .map_err(|_| ConfigError::Shape(String::from(key))),
        None => Ok(None),
    }
}

fn real<S: TensorSource>(gguf: &Gguf<S>, key: &str) -> Result<f32, ConfigError> {
    optional_real(gguf, key)?.ok_or_else(|| ConfigError::Missing(String::from(key)))
}

fn optional_real<S: TensorSource>(
    gguf: &Gguf<S>,
    key: &str,
) -> Result<Option<f32>, ConfigError> {
    match gguf.find_f64(key) {
        Some(value) => Ok(Some(value as f32)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gguf::GgufError;
    use alloc::format;
    use alloc::string::String;
    use alloc::vec::Vec;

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

    #[derive(Clone, Copy)]
    enum TestRope {
        None,
        Factors,
        Llama3,
        Linear,
        Unsupported,
        BadFactorsShape,
    }

    fn model_bytes() -> Vec<u8> {
        model_bytes_with("qwen2", true, TestRope::None)
    }

    fn model_bytes_with(architecture: &str, with_biases: bool, rope: TestRope) -> Vec<u8> {
        let mut entries: Vec<(&str, Vec<u64>, bool)> = vec![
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
        if !with_biases {
            entries.retain(|(name, _, _)| !name.ends_with(".bias"));
        }
        match rope {
            TestRope::Factors => entries.push(("rope_freqs.weight", vec![1], true)),
            TestRope::BadFactorsShape => entries.push(("rope_freqs.weight", vec![2], true)),
            TestRope::None
            | TestRope::Llama3
            | TestRope::Linear
            | TestRope::Unsupported => {}
        }

        let mut data = Vec::new();
        let mut infos = Vec::new();
        for (seed, (name, dims, ones)) in entries.iter().enumerate() {
            let count = dims.iter().product::<u64>() as usize;
            let offset = data.len() as u64;
            data.extend_from_slice(&values(seed, count, *ones));
            infos.push((*name, dims.clone(), offset));
        }

        let mut metadata = Vec::new();
        meta_string(&mut metadata, "general.architecture", architecture);
        meta_u32(&mut metadata, &format!("{architecture}.block_count"), 1);
        meta_u32(
            &mut metadata,
            &format!("{architecture}.embedding_length"),
            4,
        );
        meta_u32(
            &mut metadata,
            &format!("{architecture}.feed_forward_length"),
            8,
        );
        meta_u32(
            &mut metadata,
            &format!("{architecture}.attention.head_count"),
            2,
        );
        meta_u32(
            &mut metadata,
            &format!("{architecture}.attention.head_count_kv"),
            1,
        );
        meta_f32(
            &mut metadata,
            &format!("{architecture}.attention.layer_norm_rms_epsilon"),
            1e-6,
        );
        meta_f32(
            &mut metadata,
            &format!("{architecture}.rope.freq_base"),
            10_000.0,
        );
        if architecture == "llama" {
            meta_u32(&mut metadata, "llama.rope.dimension_count", 2);
        }
        match rope {
            TestRope::Llama3 => {
                meta_string(
                    &mut metadata,
                    &format!("{architecture}.rope.scaling.type"),
                    "llama3",
                );
                meta_f32(
                    &mut metadata,
                    &format!("{architecture}.rope.scaling.factor"),
                    32.0,
                );
                meta_f32(
                    &mut metadata,
                    &format!("{architecture}.rope.scaling.low_freq_factor"),
                    1.0,
                );
                meta_f32(
                    &mut metadata,
                    &format!("{architecture}.rope.scaling.high_freq_factor"),
                    4.0,
                );
                meta_u32(
                    &mut metadata,
                    &format!("{architecture}.rope.scaling.original_context_length"),
                    8192,
                );
            }
            TestRope::Linear => {
                meta_string(
                    &mut metadata,
                    &format!("{architecture}.rope.scaling.type"),
                    "linear",
                );
                meta_f32(
                    &mut metadata,
                    &format!("{architecture}.rope.scaling.factor"),
                    8.0,
                );
            }
            TestRope::Unsupported => {
                meta_string(
                    &mut metadata,
                    &format!("{architecture}.rope.scaling.type"),
                    "yarn",
                );
            }
            TestRope::None | TestRope::Factors | TestRope::BadFactorsShape => {}
        }
        let mut metadata_count = 8u64 + u64::from(architecture == "llama");
        match rope {
            TestRope::Llama3 => metadata_count += 5,
            TestRope::Linear => metadata_count += 2,
            TestRope::Unsupported => metadata_count += 1,
            TestRope::None | TestRope::Factors | TestRope::BadFactorsShape => {}
        }

        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC.to_le_bytes());
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&(infos.len() as u64).to_le_bytes());
        out.extend_from_slice(&metadata_count.to_le_bytes());
        out.extend_from_slice(&metadata);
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

    fn config(bytes: &[u8]) -> Result<Config, ConfigError> {
        let gguf = Gguf::open(bytes).expect("parse");
        Config::from_gguf(&gguf)
    }

    #[test]
    fn reads_qwen_config() {
        let bytes = model_bytes();
        let config = config(&bytes).expect("config");
        assert_eq!(config.architecture, Architecture::Qwen2);
        assert_eq!(config.layers, 1);
        assert_eq!(config.hidden, 4);
        assert_eq!(config.feed_forward, 8);
        assert_eq!(config.heads, 2);
        assert_eq!(config.heads_kv, 1);
        assert_eq!(config.head_dim, 2);
        assert_eq!(config.q_dim, 4);
        assert_eq!(config.vocab, 8);
        assert_eq!(config.kv_dim(), 2);
        assert_eq!(config.activation, Activation::Silu);
        assert_eq!(config.embedding_scale, 1.0);
        assert!(!config.qk_norm);
        assert!(!config.post_norms);
        assert!(!config.layer_is_sliding(0));
    }

    #[test]
    fn reads_llama_config_with_factors_and_no_biases() {
        let bytes = model_bytes_with("llama", false, TestRope::Factors);
        let config = config(&bytes).expect("config");
        assert_eq!(config.architecture, Architecture::Llama);
        assert_eq!(config.rope_scaling, RopeScaling::Factors);
        assert_eq!(config.head_dim, 2);
    }

    #[test]
    fn reads_llama3_scaling_metadata() {
        let bytes = model_bytes_with("llama", false, TestRope::Llama3);
        let config = config(&bytes).expect("config");
        assert_eq!(
            config.rope_scaling,
            RopeScaling::Llama3 {
                factor: 32.0,
                low_freq_factor: 1.0,
                high_freq_factor: 4.0,
                original_context: 8192,
            }
        );
    }

    #[test]
    fn reads_linear_scaling_metadata() {
        let bytes = model_bytes_with("llama", false, TestRope::Linear);
        let config = config(&bytes).expect("config");
        assert_eq!(config.rope_scaling, RopeScaling::Linear { factor: 8.0 });
        assert_eq!(config.rope_local_scaling, RopeScaling::Linear { factor: 8.0 });
    }

    #[test]
    fn rejects_unsupported_rope_scaling() {
        let bytes = model_bytes_with("llama", false, TestRope::Unsupported);
        assert_eq!(
            config(&bytes),
            Err(ConfigError::UnsupportedRopeScaling(String::from("yarn")))
        );
    }

    #[test]
    fn rejects_bad_rope_factors_shape() {
        let bytes = model_bytes_with("llama", false, TestRope::BadFactorsShape);
        assert_eq!(
            config(&bytes),
            Err(ConfigError::Shape(String::from("rope_freqs.weight")))
        );
    }

    #[test]
    fn rejects_unknown_architecture() {
        let bytes = model_bytes();
        let mut changed = bytes.clone();
        let position = bytes
            .windows(5)
            .position(|window| window == b"qwen2")
            .expect("architecture");
        changed[position..position + 5].copy_from_slice(b"mamba");
        let gguf = Gguf::open(changed.as_slice()).expect("parse");
        assert_eq!(
            Config::from_gguf(&gguf),
            Err(ConfigError::Architecture(String::from("mamba")))
        );
    }

    #[test]
    fn reports_unknown_architecture_with_supported_list() {
        let error = ConfigError::Architecture(String::from("granite")).to_string();
        let lines: Vec<&str> = error.lines().collect();
        assert_eq!(lines[0], "architecture granite is not supported");
        assert_eq!(lines[1], "supported architectures:");
        assert_eq!(lines.len(), Architecture::ALL.len() + 2);
        for (index, architecture) in Architecture::ALL.iter().enumerate() {
            assert_eq!(lines[index + 2], format!("  {}", architecture.name()));
            assert_eq!(
                Architecture::from_name(architecture.name()),
                Some(*architecture)
            );
        }
    }

    #[test]
    fn rejects_missing_architecture() {
        let bytes = model_bytes();
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        assert!(matches!(
            Gguf::open(&bytes[..8]).err(),
            Some(GgufError::Truncated)
        ));
        let _ = gguf;
    }
}
