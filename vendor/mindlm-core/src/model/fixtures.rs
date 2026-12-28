use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::gguf::Gguf;

use super::Model;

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
pub(super) enum TestRope {
    None,
    Factors,
    Llama3,
    Linear,
    BadFactorsShape,
}

pub(super) fn model_bytes() -> Vec<u8> {
    model_bytes_with("qwen2", true, TestRope::None)
}

pub(super) fn model_bytes_with(architecture: &str, with_biases: bool, rope: TestRope) -> Vec<u8> {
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
        TestRope::None | TestRope::Llama3 | TestRope::Linear => {}
    }
    if architecture == "qwen3" {
        entries.push(("blk.0.attn_q_norm.weight", vec![2], true));
        entries.push(("blk.0.attn_k_norm.weight", vec![2], true));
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
        TestRope::None | TestRope::Factors | TestRope::BadFactorsShape => {}
    }
    let mut metadata_count = 8u64 + u64::from(architecture == "llama");
    match rope {
        TestRope::Llama3 => metadata_count += 5,
        TestRope::Linear => metadata_count += 2,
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

pub(super) fn load(bytes: &[u8], capacity: usize) -> Model<'static> {
    let gguf = Gguf::open(bytes).expect("parse");
    Model::load(&gguf, capacity).expect("load")
}

pub(super) fn phi3_bytes() -> Vec<u8> {
    phi3_bytes_with(8, 16)
}

pub(super) fn phi3_bytes_with(qkv_rows: u64, up_rows: u64) -> Vec<u8> {
    let hidden = 4u64;
    let q_dim = 4u64;
    let feed_forward = 8u64;
    let vocab = 8u64;
    let layers = 2usize;
    let mut entries: Vec<(String, Vec<u64>, bool)> = vec![
        (String::from("token_embd.weight"), vec![hidden, vocab], false),
        (String::from("output_norm.weight"), vec![hidden], true),
    ];
    for layer in 0..layers {
        let prefix = format!("blk.{layer}.");
        entries.extend([
            (format!("{prefix}attn_norm.weight"), vec![hidden], true),
            (format!("{prefix}ffn_norm.weight"), vec![hidden], true),
            (
                format!("{prefix}attn_qkv.weight"),
                vec![hidden, qkv_rows],
                false,
            ),
            (format!("{prefix}attn_output.weight"), vec![q_dim, hidden], false),
            (
                format!("{prefix}ffn_up.weight"),
                vec![hidden, up_rows],
                false,
            ),
            (
                format!("{prefix}ffn_down.weight"),
                vec![feed_forward, hidden],
                false,
            ),
        ]);
    }
    let mut data = Vec::new();
    let mut infos = Vec::new();
    for (seed, (name, dims, ones)) in entries.iter().enumerate() {
        let count = dims.iter().product::<u64>() as usize;
        let offset = data.len() as u64;
        data.extend_from_slice(&values(seed, count, *ones));
        infos.push((name.as_str(), dims.clone(), offset));
    }
    let mut metadata = Vec::new();
    meta_string(&mut metadata, "general.architecture", "phi3");
    meta_u32(&mut metadata, "phi3.block_count", layers as u32);
    meta_u32(&mut metadata, "phi3.embedding_length", hidden as u32);
    meta_u32(
        &mut metadata,
        "phi3.feed_forward_length",
        feed_forward as u32,
    );
    meta_u32(&mut metadata, "phi3.attention.head_count", 2);
    meta_u32(&mut metadata, "phi3.attention.head_count_kv", 1);
    meta_f32(
        &mut metadata,
        "phi3.attention.layer_norm_rms_epsilon",
        1e-5,
    );
    meta_f32(&mut metadata, "phi3.rope.freq_base", 250_000.0);
    meta_u32(&mut metadata, "phi3.rope.dimension_count", 2);
    meta_u32(&mut metadata, "phi3.context_length", 16);
    let mut out = Vec::new();
    out.extend_from_slice(&MAGIC.to_le_bytes());
    out.extend_from_slice(&3u32.to_le_bytes());
    out.extend_from_slice(&(infos.len() as u64).to_le_bytes());
    out.extend_from_slice(&10u64.to_le_bytes());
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

pub(super) fn gemma3_bytes(
    layers: usize,
    sliding_window: u32,
    sliding_pattern: Option<u32>,
) -> Vec<u8> {
    let hidden = 4u64;
    let q_dim = 8u64;
    let kv_dim = 4u64;
    let feed_forward = 8u64;
    let vocab = 8u64;
    let mut entries: Vec<(String, Vec<u64>, bool)> = vec![
        (String::from("token_embd.weight"), vec![hidden, vocab], false),
        (String::from("output_norm.weight"), vec![hidden], true),
    ];
    for layer in 0..layers {
        let prefix = format!("blk.{layer}.");
        entries.extend([
            (format!("{prefix}attn_norm.weight"), vec![hidden], true),
            (format!("{prefix}ffn_norm.weight"), vec![hidden], true),
            (
                format!("{prefix}post_attention_norm.weight"),
                vec![hidden],
                true,
            ),
            (format!("{prefix}post_ffw_norm.weight"), vec![hidden], true),
            (format!("{prefix}attn_q_norm.weight"), vec![4], true),
            (format!("{prefix}attn_k_norm.weight"), vec![4], true),
            (format!("{prefix}attn_q.weight"), vec![hidden, q_dim], false),
            (format!("{prefix}attn_k.weight"), vec![hidden, kv_dim], false),
            (format!("{prefix}attn_v.weight"), vec![hidden, kv_dim], false),
            (format!("{prefix}attn_output.weight"), vec![q_dim, hidden], false),
            (
                format!("{prefix}ffn_gate.weight"),
                vec![hidden, feed_forward],
                false,
            ),
            (
                format!("{prefix}ffn_up.weight"),
                vec![hidden, feed_forward],
                false,
            ),
            (
                format!("{prefix}ffn_down.weight"),
                vec![feed_forward, hidden],
                false,
            ),
        ]);
    }

    let mut data = Vec::new();
    let mut infos = Vec::new();
    for (seed, (name, dims, ones)) in entries.iter().enumerate() {
        let count = dims.iter().product::<u64>() as usize;
        let offset = data.len() as u64;
        data.extend_from_slice(&values(seed, count, *ones));
        infos.push((name.as_str(), dims.clone(), offset));
    }

    let mut metadata = Vec::new();
    meta_string(&mut metadata, "general.architecture", "gemma3");
    meta_u32(&mut metadata, "gemma3.block_count", layers as u32);
    meta_u32(&mut metadata, "gemma3.embedding_length", hidden as u32);
    meta_u32(
        &mut metadata,
        "gemma3.feed_forward_length",
        feed_forward as u32,
    );
    meta_u32(&mut metadata, "gemma3.attention.head_count", 2);
    meta_u32(&mut metadata, "gemma3.attention.head_count_kv", 1);
    meta_u32(&mut metadata, "gemma3.attention.key_length", 4);
    meta_u32(&mut metadata, "gemma3.attention.value_length", 4);
    meta_u32(
        &mut metadata,
        "gemma3.attention.sliding_window",
        sliding_window,
    );
    let mut metadata_count = 9u64;
    if let Some(pattern) = sliding_pattern {
        meta_u32(
            &mut metadata,
            "gemma3.attention.sliding_window_pattern",
            pattern,
        );
        metadata_count += 1;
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
