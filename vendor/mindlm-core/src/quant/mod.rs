mod dot;
mod dot_scalar;
mod dot_simd;
pub(crate) mod half;
mod kquant;
mod legacy;
mod prepared;
#[cfg(test)]
pub(crate) mod repack;

pub use dot::{dot, dot_rows, dot_rows_batch};
pub(crate) use dot::{dot_rows_batch_prepared, dot_rows_prepared};
pub(crate) use dot_simd::prepared_possible as prepared_active;
pub use dot_simd::{backend, level, set_int8_kinds, set_level, supported, Level};
pub(crate) use prepared::PreparedInput;

use core::fmt;

use crate::gguf::TensorType;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QuantError {
    Unsupported(TensorType),
    NotWholeBlocks { bytes: usize, block: usize },
    RowShape { row_bytes: usize, block: usize },
    OutputMismatch { expected: usize, found: usize },
    InputMismatch { expected: usize, found: usize },
    PreparedMismatch { expected: usize, found: usize },
    OutOfMemory,
}

impl fmt::Display for QuantError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(kind) => {
                write!(f, "tensor type {} is not supported yet", kind.name())
            }
            Self::NotWholeBlocks { bytes, block } => write!(
                f,
                "source of {bytes} bytes is not a whole number of {block}-byte blocks"
            ),
            Self::RowShape { row_bytes, block } => write!(
                f,
                "row of {row_bytes} bytes is not a whole number of {block}-byte blocks"
            ),
            Self::OutputMismatch { expected, found } => {
                write!(f, "output holds {found} values, expected {expected}")
            }
            Self::InputMismatch { expected, found } => {
                write!(f, "input holds {found} values, expected {expected}")
            }
            Self::PreparedMismatch { expected, found } => {
                write!(
                    f,
                    "prepared input mismatch: expected {expected}, found {found}"
                )
            }
            Self::OutOfMemory => write!(f, "not enough memory for prepared input"),
        }
    }
}

pub fn dequantize(kind: TensorType, src: &[u8], out: &mut [f32]) -> Result<(), QuantError> {
    let layout = kind.layout();
    let block = layout.bytes as usize;
    let elements = layout.elements as usize;

    if !src.len().is_multiple_of(block) {
        return Err(QuantError::NotWholeBlocks {
            bytes: src.len(),
            block,
        });
    }
    let blocks = src.len() / block;
    let expected = blocks * elements;
    if out.len() != expected {
        return Err(QuantError::OutputMismatch {
            expected,
            found: out.len(),
        });
    }

    match kind {
        TensorType::F32 => f32_rows(src, out),
        TensorType::F16 => half::f16_rows(src, out),
        TensorType::Bf16 => half::bf16_rows(src, out),
        TensorType::Q4_0 => legacy::q4_0(src, out),
        TensorType::Q5_0 => legacy::q5_0(src, out),
        TensorType::Q8_0 => legacy::q8_0(src, out),
        TensorType::Q4K => kquant::q4_k(src, out),
        TensorType::Q5K => kquant::q5_k(src, out),
        TensorType::Q6K => kquant::q6_k(src, out),
        other => return Err(QuantError::Unsupported(other)),
    }
    Ok(())
}

fn f32_rows(src: &[u8], out: &mut [f32]) {
    for (bytes, value) in src.chunks_exact(4).zip(out.iter_mut()) {
        *value = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const SUPPORTED: [TensorType; 9] = [
        TensorType::F32,
        TensorType::F16,
        TensorType::Bf16,
        TensorType::Q4_0,
        TensorType::Q5_0,
        TensorType::Q8_0,
        TensorType::Q4K,
        TensorType::Q5K,
        TensorType::Q6K,
    ];

    #[test]
    fn decodes_plain_floats() {
        let mut out = [0f32; 2];
        dequantize(
            TensorType::F32,
            &[0x00, 0x00, 0x80, 0x3F, 0x00, 0x00, 0x00, 0xC0],
            &mut out,
        )
        .expect("decode");
        assert_eq!(out, [1.0, -2.0]);
    }

    #[test]
    fn zero_blocks_give_zero_values() {
        for kind in SUPPORTED {
            let block = kind.layout().bytes as usize;
            let elements = kind.layout().elements as usize;
            let src = vec![0u8; block * 3];
            let mut out = vec![0f32; elements * 3];
            dequantize(kind, &src, &mut out).expect("decode");
            assert!(out.iter().all(|&value| value == 0.0), "{}", kind.name());
        }
    }

    #[test]
    fn rejects_unsupported_types() {
        let block = TensorType::Q3K.layout().bytes as usize;
        let src = vec![0u8; block];
        let mut out = vec![0f32; 256];
        assert_eq!(
            dequantize(TensorType::Q3K, &src, &mut out),
            Err(QuantError::Unsupported(TensorType::Q3K))
        );
    }

    #[test]
    fn rejects_partial_blocks() {
        let mut out = vec![0f32; 32];
        assert_eq!(
            dequantize(TensorType::Q4_0, &[0u8; 17], &mut out),
            Err(QuantError::NotWholeBlocks {
                bytes: 17,
                block: 18
            })
        );
        let mut q5_k = vec![0f32; 256];
        assert_eq!(
            dequantize(TensorType::Q5K, &[0u8; 175], &mut q5_k),
            Err(QuantError::NotWholeBlocks {
                bytes: 175,
                block: 176
            })
        );
    }

    #[test]
    fn rejects_wrong_output_size() {
        let mut out = vec![0f32; 31];
        assert_eq!(
            dequantize(TensorType::Q4_0, &[0u8; 18], &mut out),
            Err(QuantError::OutputMismatch {
                expected: 32,
                found: 31
            })
        );
    }
}
