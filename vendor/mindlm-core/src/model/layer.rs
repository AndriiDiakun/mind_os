use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use super::architecture::Activation;
use super::config::Config;
use super::error::ModelError;
use super::zeroed_f32;
use crate::tensor::Weights;

pub(super) struct Matrix {
    pub(super) name: String,
    pub(super) start_row: usize,
    pub(super) rows: usize,
}

impl Matrix {
    pub(super) fn full(
        weights: &Weights<'_>,
        name: &str,
        rows: usize,
        columns: usize,
    ) -> Result<Self, ModelError> {
        weight(weights, name, rows, columns)?;
        Ok(Self {
            name: name.to_string(),
            start_row: 0,
            rows,
        })
    }

    pub(super) fn range(
        weights: &Weights<'_>,
        name: &str,
        start_row: usize,
        rows: usize,
        total_rows: usize,
        columns: usize,
    ) -> Result<Self, ModelError> {
        weight(weights, name, total_rows, columns)?;
        if start_row
            .checked_add(rows)
            .is_none_or(|end| end > total_rows)
        {
            return Err(ModelError::Shape(name.to_string()));
        }
        Ok(Self {
            name: name.to_string(),
            start_row,
            rows,
        })
    }
}

pub(super) struct Layer {
    pub(super) attn_norm: Vec<f32>,
    pub(super) ffn_norm: Vec<f32>,
    pub(super) post_attention_norm: Vec<f32>,
    pub(super) post_ffn_norm: Vec<f32>,
    pub(super) attn_q_norm: Vec<f32>,
    pub(super) attn_k_norm: Vec<f32>,
    pub(super) attn_q: Matrix,
    pub(super) attn_k: Matrix,
    pub(super) attn_v: Matrix,
    pub(super) attn_output: Matrix,
    pub(super) ffn_gate: Matrix,
    pub(super) ffn_up: Matrix,
    pub(super) ffn_down: Matrix,
    pub(super) attn_q_bias: Vec<f32>,
    pub(super) attn_k_bias: Vec<f32>,
    pub(super) attn_v_bias: Vec<f32>,
}

impl Layer {
    pub(super) fn load(
        weights: &Weights<'_>,
        index: usize,
        config: &Config,
    ) -> Result<Self, ModelError> {
        let hidden = config.hidden;
        let head_dim = config.head_dim;
        let q_dim = config.q_dim;
        let kv_dim = config.kv_dim();
        let feed_forward = config.feed_forward;

        let qk_norm = if config.qk_norm {
            Some((
                vector(weights, &format!("blk.{index}.attn_q_norm.weight"), head_dim)?,
                vector(weights, &format!("blk.{index}.attn_k_norm.weight"), head_dim)?,
            ))
        } else {
            None
        };
        let post_norms = if config.post_norms {
            Some((
                vector(
                    weights,
                    &format!("blk.{index}.post_attention_norm.weight"),
                    hidden,
                )?,
                vector(weights, &format!("blk.{index}.post_ffw_norm.weight"), hidden)?,
            ))
        } else {
            None
        };

        let qkv_name = format!("blk.{index}.attn_qkv.weight");
        let (attn_q, attn_k, attn_v) = if weights.has(&qkv_name) {
            let total = q_dim
                .checked_add(
                    kv_dim
                        .checked_mul(2)
                        .ok_or_else(|| ModelError::Shape(qkv_name.clone()))?,
                )
                .ok_or_else(|| ModelError::Shape(qkv_name.clone()))?;
            (
                Matrix::range(weights, &qkv_name, 0, q_dim, total, hidden)?,
                Matrix::range(weights, &qkv_name, q_dim, kv_dim, total, hidden)?,
                Matrix::range(
                    weights,
                    &qkv_name,
                    q_dim + kv_dim,
                    kv_dim,
                    total,
                    hidden,
                )?,
            )
        } else {
            (
                Matrix::full(
                    weights,
                    &format!("blk.{index}.attn_q.weight"),
                    q_dim,
                    hidden,
                )?,
                Matrix::full(
                    weights,
                    &format!("blk.{index}.attn_k.weight"),
                    kv_dim,
                    hidden,
                )?,
                Matrix::full(
                    weights,
                    &format!("blk.{index}.attn_v.weight"),
                    kv_dim,
                    hidden,
                )?,
            )
        };
        let gate_name = format!("blk.{index}.ffn_gate.weight");
        let up_name = format!("blk.{index}.ffn_up.weight");
        let (ffn_gate, ffn_up) = if weights.has(&gate_name) {
            (
                Matrix::full(weights, &gate_name, feed_forward, hidden)?,
                Matrix::full(weights, &up_name, feed_forward, hidden)?,
            )
        } else {
            let total = feed_forward
                .checked_mul(2)
                .ok_or_else(|| ModelError::Shape(up_name.clone()))?;
            (
                Matrix::range(weights, &up_name, 0, feed_forward, total, hidden)?,
                Matrix::range(weights, &up_name, feed_forward, feed_forward, total, hidden)?,
            )
        };

        let (post_attention_norm, post_ffn_norm) = match post_norms {
            Some((attention, ffn)) => (attention, ffn),
            None => (Vec::new(), Vec::new()),
        };
        let (attn_q_norm, attn_k_norm) = match qk_norm {
            Some((query, key)) => (query, key),
            None => (Vec::new(), Vec::new()),
        };
        Ok(Self {
            attn_norm: vector(weights, &format!("blk.{index}.attn_norm.weight"), hidden)?,
            ffn_norm: vector(weights, &format!("blk.{index}.ffn_norm.weight"), hidden)?,
            post_attention_norm,
            post_ffn_norm,
            attn_q_norm,
            attn_k_norm,
            attn_q,
            attn_k,
            attn_v,
            attn_output: Matrix::full(
                weights,
                &format!("blk.{index}.attn_output.weight"),
                hidden,
                q_dim,
            )?,
            ffn_gate,
            ffn_up,
            ffn_down: Matrix::full(
                weights,
                &format!("blk.{index}.ffn_down.weight"),
                hidden,
                feed_forward,
            )?,
            attn_q_bias: bias(weights, &format!("blk.{index}.attn_q.bias"), q_dim)?,
            attn_k_bias: bias(weights, &format!("blk.{index}.attn_k.bias"), kv_dim)?,
            attn_v_bias: bias(weights, &format!("blk.{index}.attn_v.bias"), kv_dim)?,
        })
    }
}

pub(super) fn weight(
    weights: &Weights<'_>,
    name: &str,
    rows: usize,
    columns: usize,
) -> Result<String, ModelError> {
    let tensor = weights.get(name)?;
    let found_rows = tensor
        .rows()
        .ok_or_else(|| ModelError::Shape(name.to_string()))?;
    if found_rows != rows || tensor.row_len() != columns {
        return Err(ModelError::Shape(name.to_string()));
    }
    Ok(name.to_string())
}

pub(super) fn vector(
    weights: &Weights<'_>,
    name: &str,
    len: usize,
) -> Result<Vec<f32>, ModelError> {
    let tensor = weights.get(name)?;
    if tensor.elements() != len {
        return Err(ModelError::Shape(name.to_string()));
    }
    let mut values = zeroed_f32(len).ok_or(ModelError::Memory)?;
    tensor.dequantize(&mut values)?;
    Ok(values)
}

fn bias(weights: &Weights<'_>, name: &str, len: usize) -> Result<Vec<f32>, ModelError> {
    if !weights.has(name) {
        return Ok(Vec::new());
    }
    vector(weights, name, len)
}

pub(super) fn add_bias(out: &mut [f32], bias: &[f32]) {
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

pub(super) fn activate(kind: Activation, value: f32) -> f32 {
    match kind {
        Activation::Silu => silu(value),
        Activation::GeluTanh => {
            let inner = 0.797_884_6 * (value + 0.044_715 * value * value * value);
            0.5 * value * (1.0 + libm::tanhf(inner))
        }
    }
}
