use crate::gguf::TensorType;
use crate::quant::prepared::PreparedInput;
use crate::quant::QuantError;

mod detect;

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
mod avx1;
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
mod int8;
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
mod kquant;
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
mod legacy;
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
mod shared;

pub use detect::{backend, level, set_level, supported, Level};
#[cfg(all(feature = "simd", target_arch = "x86_64"))]
pub use int8::set_kinds as set_int8_kinds;

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
type RowsKernel = unsafe fn(&[u8], usize, &[f32], &mut [f32]);

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
fn rows_kernel(kind: TensorType, level: Level) -> Option<RowsKernel> {
    Some(match level {
        Level::Avx2 => match kind {
            TensorType::Q4_0 => legacy::q4_0_rows,
            TensorType::Q5_0 => legacy::q5_0_rows,
            TensorType::Q8_0 => legacy::q8_0_rows,
            TensorType::Q4K => kquant::q4_k_rows,
            TensorType::Q5K => kquant::q5_k_rows,
            TensorType::Q6K => kquant::q6_k_rows,
            _ => return None,
        },
        Level::Sse41 => match kind {
            TensorType::Q4_0 => avx1::q4_0_rows,
            TensorType::Q5_0 => avx1::q5_0_rows,
            TensorType::Q8_0 => avx1::q8_0_rows,
            TensorType::Q4K => avx1::q4_k_rows,
            TensorType::Q5K => avx1::q5_k_rows,
            TensorType::Q6K => avx1::q6_k_rows,
            _ => return None,
        },
        Level::Scalar => return None,
    })
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
type BatchKernel = unsafe fn(&[u8], usize, &[f32], usize, &mut [f32]);

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
fn batch_kernel(kind: TensorType, level: Level) -> Option<BatchKernel> {
    Some(match level {
        Level::Avx2 => match kind {
            TensorType::Q8_0 => legacy::q8_0_rows_batch,
            TensorType::Q4K => kquant::q4_k_rows_batch,
            TensorType::Q5K => kquant::q5_k_rows_batch,
            TensorType::Q6K => kquant::q6_k_rows_batch,
            _ => return None,
        },
        Level::Sse41 => match kind {
            TensorType::Q8_0 => avx1::q8_0_rows_batch,
            TensorType::Q4K => avx1::q4_k_rows_batch,
            TensorType::Q5K => avx1::q5_k_rows_batch,
            TensorType::Q6K => avx1::q6_k_rows_batch,
            _ => return None,
        },
        Level::Scalar => return None,
    })
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
pub fn dot(kind: TensorType, weights: &[u8], input: &[f32]) -> Option<f32> {
    if !supported() {
        return None;
    }
    if weights.is_empty() {
        return Some(0.0);
    }
    let mut out = [0f32];
    dot_rows(kind, weights, weights.len(), input, &mut out)?;
    Some(out[0])
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
pub fn dot_rows(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    input: &[f32],
    out: &mut [f32],
) -> Option<()> {
    let level = level();
    if level == Level::Scalar {
        return None;
    }
    if level == Level::Avx2 && int8::enabled(kind) {
        return int8::dot_rows(kind, weights, row_bytes, input, out);
    }
    let kernel = rows_kernel(kind, level)?;
    unsafe { kernel(weights, row_bytes, input, out) };
    Some(())
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
pub fn dot_rows_batch(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    inputs: &[f32],
    tokens: usize,
    out: &mut [f32],
) -> Option<()> {
    let level = level();
    if level == Level::Scalar {
        return None;
    }
    if level == Level::Avx2 && int8::enabled(kind) {
        return int8::dot_rows_batch(kind, weights, row_bytes, inputs, tokens, out);
    }
    let kernel = batch_kernel(kind, level)?;
    unsafe { kernel(weights, row_bytes, inputs, tokens, out) };
    Some(())
}

#[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
pub fn set_int8_kinds(_kinds: &[TensorType]) {}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
pub(crate) fn prepare_input_avx2(
    input: &[f32],
    prepared: &mut PreparedInput,
) -> Option<Result<(), QuantError>> {
    if level() != Level::Avx2 {
        return None;
    }
    Some(unsafe { int8::activation::prepare_avx2(input, prepared) })
}

#[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
pub(crate) fn prepare_input_avx2(
    _input: &[f32],
    _prepared: &mut PreparedInput,
) -> Option<Result<(), QuantError>> {
    None
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
pub(crate) fn prepared_enabled(kind: TensorType) -> bool {
    level() == Level::Avx2 && int8::enabled(kind)
}

#[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
pub(crate) fn prepared_enabled(_kind: TensorType) -> bool {
    false
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
pub(crate) fn prepared_possible() -> bool {
    level() == Level::Avx2 && int8::any_enabled()
}

#[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
pub(crate) fn prepared_possible() -> bool {
    false
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
pub(crate) fn dot_rows_prepared(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    prepared: &PreparedInput,
    out: &mut [f32],
) -> Option<()> {
    let level = level();
    if level == Level::Scalar {
        return None;
    }
    if level == Level::Avx2 && int8::enabled(kind) {
        return int8::dot_rows_prepared(kind, weights, row_bytes, prepared, out);
    }
    None
}

#[cfg(all(feature = "simd", target_arch = "x86_64"))]
pub(crate) fn dot_rows_batch_prepared(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    prepared: &[PreparedInput],
    tokens: usize,
    out: &mut [f32],
) -> Option<()> {
    let level = level();
    if level == Level::Scalar {
        return None;
    }
    if level == Level::Avx2 && int8::enabled(kind) {
        return int8::dot_rows_batch_prepared(kind, weights, row_bytes, prepared, tokens, out);
    }
    None
}

#[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
pub(crate) fn dot_rows_prepared(
    _kind: TensorType,
    _weights: &[u8],
    _row_bytes: usize,
    _prepared: &PreparedInput,
    _out: &mut [f32],
) -> Option<()> {
    None
}

#[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
pub(crate) fn dot_rows_batch_prepared(
    _kind: TensorType,
    _weights: &[u8],
    _row_bytes: usize,
    _prepared: &[PreparedInput],
    _tokens: usize,
    _out: &mut [f32],
) -> Option<()> {
    None
}

#[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
pub fn dot(_kind: TensorType, _weights: &[u8], _input: &[f32]) -> Option<f32> {
    None
}

#[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
pub fn dot_rows(
    _kind: TensorType,
    _weights: &[u8],
    _row_bytes: usize,
    _input: &[f32],
    _out: &mut [f32],
) -> Option<()> {
    None
}

#[cfg(not(all(feature = "simd", target_arch = "x86_64")))]
pub fn dot_rows_batch(
    _kind: TensorType,
    _weights: &[u8],
    _row_bytes: usize,
    _inputs: &[f32],
    _tokens: usize,
    _out: &mut [f32],
) -> Option<()> {
    None
}
