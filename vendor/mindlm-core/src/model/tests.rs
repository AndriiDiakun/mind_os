use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::gguf::Gguf;

use super::fixtures::*;
use super::rope::RopeLayout;
use super::{Activation, Architecture, Config, ConfigError, Model, ModelError, RopeScaling};

#[test]
fn reads_qwen3_config_and_applies_qk_norm() {
    let bytes = model_bytes_with("qwen3", false, TestRope::None);
    let gguf = Gguf::open(bytes.as_slice()).expect("parse");
    let config = Config::from_gguf(&gguf).expect("config");
    assert_eq!(config.architecture, Architecture::Qwen3);
    assert_eq!(config.head_dim, 2);
    assert_eq!(config.q_dim, 4);
    assert_eq!(config.kv_dim(), 2);
    assert_eq!(config.activation, Activation::Silu);
    assert_eq!(config.embedding_scale, 1.0);
    assert!(config.qk_norm);
    assert!(!config.post_norms);
    assert_eq!(config.rope_scaling, RopeScaling::None);
    assert_eq!(config.architecture.rope_layout(), RopeLayout::Half);

    let mut batch = load(&bytes, 8);
    let mut single = load(&bytes, 8);
    let mut batch_logits = vec![0f32; batch.config().vocab];
    let mut single_logits = vec![0f32; single.config().vocab];
    let tokens = [3u32, 5, 2, 6, 1, 7];
    batch.forward_batch(&tokens).expect("batch");
    for token in tokens {
        single.forward(token).expect("single");
    }
    batch.logits(&mut batch_logits).expect("logits");
    single.logits(&mut single_logits).expect("logits");
    for (left, right) in batch_logits.iter().zip(&single_logits) {
        assert!((left - right).abs() < 1e-4);
    }
    assert!(batch_logits.iter().all(|value| value.is_finite()));
    assert!(batch_logits.iter().any(|value| *value != 0.0));
}

#[test]
fn reads_phi3_fused_projections_and_preserves_batch_equivalence() {
    let bytes = phi3_bytes();
    let gguf = Gguf::open(bytes.as_slice()).expect("parse");
    let config = Config::from_gguf(&gguf).expect("config");
    assert_eq!(config.architecture, Architecture::Phi3);
    assert_eq!(config.layers, 2);
    assert_eq!(config.hidden, 4);
    assert_eq!(config.head_dim, 2);
    assert_eq!(config.q_dim, 4);
    assert_eq!(config.kv_dim(), 2);
    assert_eq!(config.feed_forward, 8);
    assert_eq!(config.activation, Activation::Silu);
    assert_eq!(config.embedding_scale, 1.0);
    assert!(!config.qk_norm);
    assert!(!config.post_norms);
    assert_eq!(config.rope_theta, 250_000.0);
    assert_eq!(config.context_length, Some(16));

    let mut batch = load(&bytes, 8);
    let mut single = load(&bytes, 8);
    let mut batch_logits = vec![0f32; batch.config().vocab];
    let mut single_logits = vec![0f32; single.config().vocab];
    let tokens = [3u32, 5, 2, 6, 1, 7];
    batch.forward_batch(&tokens).expect("batch");
    for token in tokens {
        single.forward(token).expect("single");
    }
    batch.logits(&mut batch_logits).expect("logits");
    single.logits(&mut single_logits).expect("logits");
    for (left, right) in batch_logits.iter().zip(&single_logits) {
        assert!((left - right).abs() < 1e-4);
    }
    assert!(batch_logits.iter().all(|value| value.is_finite()));
    assert!(batch_logits.iter().any(|value| *value != 0.0));
}

#[test]
fn rejects_malformed_phi3_fused_shapes() {
    let bad_qkv = phi3_bytes_with(6, 16);
    let gguf = Gguf::open(bad_qkv.as_slice()).expect("parse");
    assert_eq!(
        Model::load(&gguf, 8).err(),
        Some(ModelError::Shape(String::from("blk.0.attn_qkv.weight")))
    );
    let bad_up = phi3_bytes_with(8, 8);
    let gguf = Gguf::open(bad_up.as_slice()).expect("parse");
    assert_eq!(
        Model::load(&gguf, 8).err(),
        Some(ModelError::Shape(String::from("blk.0.ffn_up.weight")))
    );
}

#[test]
fn reads_gemma3_defaults_and_preserves_batch_equivalence() {
    let bytes = gemma3_bytes(2, 2, Some(2));
    let gguf = Gguf::open(bytes.as_slice()).expect("parse");
    let config = Config::from_gguf(&gguf).expect("config");
    assert_eq!(config.architecture, Architecture::Gemma3);
    assert_eq!(config.hidden, 4);
    assert_eq!(config.head_dim, 4);
    assert_eq!(config.q_dim, 8);
    assert_eq!(config.kv_dim(), 4);
    assert_eq!(config.rms_epsilon, 1e-6);
    assert_eq!(config.activation, Activation::GeluTanh);
    assert_eq!(config.embedding_scale, 2.0);
    assert_eq!(config.attention_scale, 0.5);
    assert!(config.qk_norm);
    assert!(config.post_norms);
    assert_eq!(config.rope_theta, 1_000_000.0);
    assert_eq!(config.rope_scaling, RopeScaling::Linear { factor: 8.0 });
    assert_eq!(config.rope_local_theta, 10_000.0);
    assert_eq!(config.rope_local_scaling, RopeScaling::None);
    assert_eq!(config.sliding_window, 2);
    assert_eq!(config.sliding_pattern, 2);
    assert!(config.layer_is_sliding(0));
    assert!(!config.layer_is_sliding(1));

    let mut batch = load(&bytes, 8);
    let mut single = load(&bytes, 8);
    let mut batch_logits = vec![0f32; batch.config().vocab];
    let mut single_logits = vec![0f32; single.config().vocab];
    let tokens = [3u32, 5, 2, 6, 1, 7];
    batch.forward_batch(&tokens).expect("batch");
    for token in tokens {
        single.forward(token).expect("single");
    }
    batch.logits(&mut batch_logits).expect("logits");
    single.logits(&mut single_logits).expect("logits");
    for (left, right) in batch_logits.iter().zip(&single_logits) {
        assert!((left - right).abs() < 1e-4);
    }
    assert!(batch_logits.iter().all(|value| value.is_finite()));
    assert!(batch_logits.iter().any(|value| *value != 0.0));
}

#[test]
fn gemma3_uses_its_default_sliding_pattern() {
    let bytes = gemma3_bytes(6, 1024, None);
    let gguf = Gguf::open(bytes.as_slice()).expect("parse");
    let config = Config::from_gguf(&gguf).expect("config");
    assert_eq!(config.sliding_pattern, 6);
    for layer in 0..6 {
        assert_eq!(config.layer_is_sliding(layer), layer < 5);
    }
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
fn reads_a_llama_config_with_factors_and_no_biases() {
    let bytes = model_bytes_with("llama", false, TestRope::Factors);
    let gguf = Gguf::open(bytes.as_slice()).expect("parse");
    let config = Config::from_gguf(&gguf).expect("config");
    assert_eq!(config.architecture, Architecture::Llama);
    assert_eq!(config.rope_scaling, RopeScaling::Factors);
    assert_eq!(config.head_dim, 2);
    let mut model = load(&bytes, 4);
    let mut logits = vec![0f32; model.config().vocab];
    model.forward(3).expect("forward");
    model.logits(&mut logits).expect("logits");
    assert!(logits.iter().all(|value| value.is_finite()));
    assert!(logits.iter().any(|value| *value != 0.0));
}

#[test]
fn reads_llama3_scaling_metadata() {
    let bytes = model_bytes_with("llama", false, TestRope::Llama3);
    let gguf = Gguf::open(bytes.as_slice()).expect("parse");
    let config = Config::from_gguf(&gguf).expect("config");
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
fn reads_linear_rope_scaling() {
    let bytes = model_bytes_with("llama", false, TestRope::Linear);
    let gguf = Gguf::open(bytes.as_slice()).expect("parse");
    let config = Config::from_gguf(&gguf).expect("config");
    assert_eq!(config.rope_scaling, RopeScaling::Linear { factor: 8.0 });
    let mut model = load(&bytes, 4);
    let mut logits = vec![0f32; model.config().vocab];
    model.forward(3).expect("forward");
    model.logits(&mut logits).expect("logits");
    assert!(logits.iter().all(|value| value.is_finite()));
}

#[test]
fn rejects_bad_rope_factors_shape() {
    let bytes = model_bytes_with("llama", false, TestRope::BadFactorsShape);
    let gguf = Gguf::open(bytes.as_slice()).expect("parse");
    assert_eq!(
        Config::from_gguf(&gguf),
        Err(ConfigError::Shape(String::from("rope_freqs.weight")))
    );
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
fn rejects_unallocatable_context() {
    let bytes = model_bytes();
    let gguf = Gguf::open(bytes.as_slice()).expect("parse");
    assert_eq!(
        Model::load(&gguf, usize::MAX / 2).err(),
        Some(ModelError::Memory)
    );
}

#[test]
fn new_architectures_reject_context_overflow() {
    let architectures = [
        model_bytes_with("qwen3", false, TestRope::None),
        phi3_bytes(),
    ];
    for bytes in architectures {
        let mut model = load(&bytes, 1);
        model.forward(1).expect("first");
        assert_eq!(model.forward(1), Err(ModelError::Capacity(1)));
    }
}

#[test]
fn rejects_unknown_architecture() {
    let bytes = model_bytes();
    let mut changed = bytes.clone();
    let position = find(&changed, b"qwen2").expect("architecture");
    changed[position..position + 5].copy_from_slice(b"mamba");
    let gguf = Gguf::open(changed.as_slice()).expect("parse");
    assert_eq!(
        Config::from_gguf(&gguf),
        Err(ConfigError::Architecture(String::from("mamba")))
    );
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}
