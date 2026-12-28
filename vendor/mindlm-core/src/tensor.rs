use alloc::borrow::Cow;
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use crate::gguf::{Gguf, GgufError, TensorInfo, TensorType};
use crate::quant::{self, PreparedInput, QuantError};
use crate::source::TensorSource;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum TensorError {
    Missing(String),
    Layout(String),
    RowOutOfRange { index: usize, rows: usize },
    Gguf(GgufError),
    Quant(QuantError),
}

impl fmt::Display for TensorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(name) => write!(f, "tensor {name} is not in the model"),
            Self::Layout(name) => write!(f, "tensor {name} does not split into whole rows"),
            Self::RowOutOfRange { index, rows } => {
                write!(f, "row {index} is out of range, the tensor has {rows} rows")
            }
            Self::Gguf(error) => write!(f, "{error}"),
            Self::Quant(error) => write!(f, "{error}"),
        }
    }
}

impl From<GgufError> for TensorError {
    fn from(error: GgufError) -> Self {
        Self::Gguf(error)
    }
}

impl From<QuantError> for TensorError {
    fn from(error: QuantError) -> Self {
        Self::Quant(error)
    }
}

pub struct Tensor<'a> {
    name: String,
    kind: TensorType,
    stored_kind: TensorType,
    dims: Vec<u64>,
    data: Cow<'a, [u8]>,
}

impl Tensor<'static> {
    pub fn load<S: TensorSource>(gguf: &Gguf<S>, name: &str) -> Result<Self, TensorError> {
        let info = gguf
            .tensor(name)
            .ok_or_else(|| TensorError::Missing(name.to_string()))?;
        Self::from_info(gguf, info)
    }

    fn from_info<S: TensorSource>(gguf: &Gguf<S>, info: &TensorInfo) -> Result<Self, TensorError> {
        if !info.is_layout_compatible() || !info.dims[0].is_multiple_of(info.kind.layout().elements)
        {
            return Err(TensorError::Layout(info.name.clone()));
        }
        let data = gguf.read_tensor_vec(info)?;
        let kind = info.kind;
        Ok(Self {
            name: info.name.clone(),
            kind,
            stored_kind: info.kind,
            dims: info.dimensions().to_vec(),
            data: Cow::Owned(data),
        })
    }
}

impl<'a> Tensor<'a> {
    pub fn from_slice(info: &TensorInfo, data: &'a [u8]) -> Result<Self, TensorError> {
        if !info.is_layout_compatible() || !info.dims[0].is_multiple_of(info.kind.layout().elements)
        {
            return Err(TensorError::Layout(info.name.clone()));
        }
        if info.byte_len() != Some(data.len() as u64) {
            return Err(TensorError::Layout(info.name.clone()));
        }
        Ok(Self {
            name: info.name.clone(),
            kind: info.kind,
            stored_kind: info.kind,
            dims: info.dimensions().to_vec(),
            data: Cow::Borrowed(data),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> TensorType {
        self.kind
    }

    pub fn stored_kind(&self) -> TensorType {
        self.stored_kind
    }

    pub fn dims(&self) -> &[u64] {
        &self.dims
    }

    pub fn row_len(&self) -> usize {
        self.dims[0] as usize
    }

    pub fn rows(&self) -> Option<usize> {
        self.dims[1..].iter().try_fold(1usize, |total, &dim| {
            let dim = usize::try_from(dim).ok()?;
            total.checked_mul(dim)
        })
    }

    pub fn row_bytes(&self) -> usize {
        let layout = self.kind.layout();
        self.row_len() / layout.elements as usize * layout.bytes as usize
    }

    pub fn elements(&self) -> usize {
        self.rows()
            .and_then(|rows| self.row_len().checked_mul(rows))
            .unwrap_or(0)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    pub fn row(&self, index: usize) -> Option<&[u8]> {
        if index >= self.rows()? {
            return None;
        }
        let row_bytes = self.row_bytes();
        let start = index.checked_mul(row_bytes)?;
        let end = start.checked_add(row_bytes)?;
        self.data.get(start..end)
    }

    pub fn dot_row(&self, index: usize, input: &[f32]) -> Result<f32, TensorError> {
        let row = self.row(index).ok_or(TensorError::RowOutOfRange {
            index,
            rows: self.rows().unwrap_or(0),
        })?;
        Ok(quant::dot(self.kind, row, input)?)
    }

    pub fn dot_rows(&self, input: &[f32], out: &mut [f32]) -> Result<(), TensorError> {
        Ok(quant::dot_rows(
            self.kind,
            &self.data,
            self.row_bytes(),
            input,
            out,
        )?)
    }

    pub fn dot_rows_batch(
        &self,
        inputs: &[f32],
        tokens: usize,
        out: &mut [f32],
    ) -> Result<(), TensorError> {
        Ok(quant::dot_rows_batch(
            self.kind,
            &self.data,
            self.row_bytes(),
            inputs,
            tokens,
            out,
        )?)
    }

    pub(crate) fn dot_rows_prepared(
        &self,
        input: &[f32],
        prepared: &PreparedInput,
        out: &mut [f32],
    ) -> Result<(), TensorError> {
        Ok(quant::dot_rows_prepared(
            self.kind,
            &self.data,
            self.row_bytes(),
            input,
            prepared,
            out,
        )?)
    }

    fn row_range(&self, start_row: usize, rows: usize) -> Result<&[u8], TensorError> {
        let row_count = self
            .rows()
            .ok_or_else(|| TensorError::Layout(self.name.clone()))?;
        let Some(end_row) = start_row.checked_add(rows) else {
            return Err(TensorError::RowOutOfRange {
                index: start_row,
                rows: row_count,
            });
        };
        if end_row > row_count {
            return Err(TensorError::RowOutOfRange {
                index: start_row,
                rows: row_count,
            });
        }
        let row_bytes = self.row_bytes();
        let start = start_row
            .checked_mul(row_bytes)
            .ok_or_else(|| TensorError::Layout(self.name.clone()))?;
        let end = end_row
            .checked_mul(row_bytes)
            .ok_or_else(|| TensorError::Layout(self.name.clone()))?;
        self.data
            .get(start..end)
            .ok_or_else(|| TensorError::Layout(self.name.clone()))
    }

    pub(crate) fn dot_rows_prepared_range(
        &self,
        input: &[f32],
        prepared: &PreparedInput,
        start_row: usize,
        out: &mut [f32],
    ) -> Result<(), TensorError> {
        let data = self.row_range(start_row, out.len())?;
        Ok(quant::dot_rows_prepared(
            self.kind,
            data,
            self.row_bytes(),
            input,
            prepared,
            out,
        )?)
    }

    pub(crate) fn dot_rows_batch_prepared_range(
        &self,
        inputs: &[f32],
        prepared: &[PreparedInput],
        tokens: usize,
        start_row: usize,
        out: &mut [f32],
    ) -> Result<(), TensorError> {
        if tokens == 0 || !out.len().is_multiple_of(tokens) {
            return Err(TensorError::Layout(self.name.clone()));
        }
        let data = self.row_range(start_row, out.len() / tokens)?;
        Ok(quant::dot_rows_batch_prepared(
            self.kind,
            data,
            self.row_bytes(),
            inputs,
            prepared,
            tokens,
            out,
        )?)
    }

    pub fn dequantize(&self, out: &mut [f32]) -> Result<(), TensorError> {
        Ok(quant::dequantize(self.kind, &self.data, out)?)
    }

    pub fn dequantize_row(&self, index: usize, out: &mut [f32]) -> Result<(), TensorError> {
        let row = self.row(index).ok_or(TensorError::RowOutOfRange {
            index,
            rows: self.rows().unwrap_or(0),
        })?;
        Ok(quant::dequantize(self.kind, row, out)?)
    }
}

pub struct Weights<'a> {
    tensors: BTreeMap<String, Tensor<'a>>,
}

impl Weights<'static> {
    pub fn load<S: TensorSource>(gguf: &Gguf<S>) -> Result<Self, TensorError> {
        let mut tensors = BTreeMap::new();
        for info in gguf.tensors() {
            let tensor = Tensor::from_info(gguf, info)?;
            tensors.insert(tensor.name.clone(), tensor);
        }
        Ok(Self { tensors })
    }
}

impl<'a> Weights<'a> {
    pub fn from_mapped(gguf: &Gguf<&'a [u8]>) -> Result<Self, TensorError> {
        let mut tensors = BTreeMap::new();
        for info in gguf.tensors() {
            let data = gguf
                .tensor_bytes(info)
                .map_err(|_| TensorError::Layout(info.name.clone()))?;
            let tensor = Tensor::from_slice(info, data)?;
            tensors.insert(tensor.name.clone(), tensor);
        }
        Ok(Self { tensors })
    }

    pub fn get(&self, name: &str) -> Result<&Tensor<'a>, TensorError> {
        self.tensors
            .get(name)
            .ok_or_else(|| TensorError::Missing(name.to_string()))
    }

    pub fn has(&self, name: &str) -> bool {
        self.tensors.contains_key(name)
    }

    pub fn len(&self) -> usize {
        self.tensors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tensors.is_empty()
    }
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

    fn model(dims: &[u64], kind: u32, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC.to_le_bytes());
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&1u64.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        push_string(&mut out, "weight");
        out.extend_from_slice(&(dims.len() as u32).to_le_bytes());
        for dim in dims {
            out.extend_from_slice(&dim.to_le_bytes());
        }
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        while out.len() % 32 != 0 {
            out.push(0);
        }
        out.extend_from_slice(data);
        out
    }

    #[test]
    fn mapped_tensor_borrows_the_source() {
        let bytes = model(&[32, 2], 2, &q4_0_data());
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        let weights = Weights::from_mapped(&gguf).expect("weights");
        let tensor = weights.get("weight").expect("tensor");
        let start = bytes.as_ptr() as usize;
        let pointer = tensor.bytes().as_ptr() as usize;
        assert!(pointer >= start && pointer < start + bytes.len());
    }

    #[test]
    fn rejects_tensor_data_past_the_end() {
        let mut bytes = model(&[32, 2], 2, &q4_0_data());
        bytes.pop();
        let error = Gguf::open(bytes.as_slice()).err().expect("error");
        assert!(matches!(error, GgufError::TensorDataOutOfRange(_)));
    }

    fn q4_0_data() -> Vec<u8> {
        let mut data = vec![0u8; 36];
        data[0..2].copy_from_slice(&0x3C00u16.to_le_bytes());
        data[18..20].copy_from_slice(&0x3C00u16.to_le_bytes());
        for byte in &mut data[2..18] {
            *byte = 0x00;
        }
        for byte in &mut data[20..36] {
            *byte = 0x88;
        }
        data
    }

    #[test]
    fn loads_rows_and_dots_them() {
        let bytes = model(&[32, 2], 2, &q4_0_data());
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        let tensor = Tensor::load(&gguf, "weight").expect("load");

        assert_eq!(tensor.name(), "weight");
        assert_eq!(tensor.kind(), TensorType::Q4_0);
        assert_eq!(tensor.dims(), &[32, 2]);
        assert_eq!(tensor.row_len(), 32);
        assert_eq!(tensor.rows(), Some(2));
        assert_eq!(tensor.row_bytes(), 18);
        assert_eq!(tensor.elements(), 64);
        assert_eq!(tensor.bytes().len(), 36);

        let ones = vec![1f32; 32];
        assert_eq!(tensor.dot_row(0, &ones).expect("dot"), -256.0);
        assert_eq!(tensor.dot_row(1, &ones).expect("dot"), 0.0);

        let mut values = vec![0f32; 64];
        tensor.dequantize(&mut values).expect("dequantize");
        assert!(values[..32].iter().all(|&value| value == -8.0));
        assert!(values[32..].iter().all(|&value| value == 0.0));

        let mut row = vec![0f32; 32];
        tensor.dequantize_row(0, &mut row).expect("row");
        assert!(row.iter().all(|&value| value == -8.0));
    }

    fn q5_0_data() -> Vec<u8> {
        let mut data = vec![0u8; 44];
        data[0..2].copy_from_slice(&0x3C00u16.to_le_bytes());
        data[22..24].copy_from_slice(&0x3800u16.to_le_bytes());
        data[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        for byte in &mut data[28..44] {
            *byte = 0xFF;
        }
        data
    }

    #[test]
    fn widens_q5_0_to_q8_0_without_changing_results() {
        let raw = q5_0_data();
        let bytes = model(&[32, 2], 6, &raw);
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        let tensor = Tensor::load(&gguf, "weight").expect("load");

        assert_eq!(tensor.stored_kind(), TensorType::Q5_0);
        assert_eq!(tensor.kind(), TensorType::Q5_0);
        assert_eq!(tensor.row_bytes(), 22);
        assert_eq!(tensor.bytes().len(), 44);

        let input: Vec<f32> = (0..32)
            .map(|index| ((index % 17) as f32 - 8.0) * 0.125)
            .collect();
        for row in 0..2 {
            let start = row * 22;
            let expected =
                quant::dot(TensorType::Q5_0, &raw[start..start + 22], &input).expect("raw");
            let actual = tensor.dot_row(row, &input).expect("repacked");
            assert_eq!(expected.to_bits(), actual.to_bits());
        }

        let mut expected = vec![0f32; 64];
        let mut actual = vec![0f32; 64];
        quant::dequantize(TensorType::Q5_0, &raw, &mut expected).expect("raw");
        tensor.dequantize(&mut actual).expect("repacked");
        assert_eq!(expected, actual);
    }

    #[test]
    fn dots_many_tokens_at_once() {
        let bytes = model(&[32, 2], 2, &q4_0_data());
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        let tensor = Tensor::load(&gguf, "weight").expect("load");

        let inputs: Vec<f32> = (0..3 * 32)
            .map(|index| ((index % 7) as f32 - 3.0) * 0.25)
            .collect();
        let mut batch = vec![0f32; 2 * 3];
        tensor
            .dot_rows_batch(&inputs, 3, &mut batch)
            .expect("batch");

        for row in 0..2 {
            for token in 0..3 {
                let expected = tensor
                    .dot_row(row, &inputs[token * 32..(token + 1) * 32])
                    .expect("single");
                assert_eq!(batch[row * 3 + token].to_bits(), expected.to_bits());
            }
        }
    }

    #[test]
    fn dots_a_row_range_without_copying() {
        let bytes = model(&[32, 2], 2, &q4_0_data());
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        let tensor = Tensor::load(&gguf, "weight").expect("load");
        let input = vec![1f32; 32];
        let prepared = PreparedInput::default();
        let mut out = [0f32; 1];
        tensor
            .dot_rows_prepared_range(&input, &prepared, 1, &mut out)
            .expect("range");
        assert_eq!(out[0].to_bits(), 0f32.to_bits());
        assert_eq!(
            tensor
                .dot_rows_prepared_range(&input, &prepared, 2, &mut out)
                .err(),
            Some(TensorError::RowOutOfRange { index: 2, rows: 2 })
        );
        assert_eq!(
            tensor
                .dot_rows_prepared_range(&input, &prepared, usize::MAX, &mut out)
                .err(),
            Some(TensorError::RowOutOfRange {
                index: usize::MAX,
                rows: 2
            })
        );
        let inputs = vec![1f32; 64];
        let prepared_batch = [PreparedInput::default(), PreparedInput::default()];
        let mut batch = [0f32; 2];
        tensor
            .dot_rows_batch_prepared_range(&inputs, &prepared_batch, 2, 0, &mut batch)
            .expect("batch range");
        assert_eq!(batch[0].to_bits(), (-256f32).to_bits());
        assert_eq!(batch[1].to_bits(), (-256f32).to_bits());
    }

    #[test]
    fn rejects_missing_tensor() {
        let bytes = model(&[32], 2, &q4_0_data()[..18]);
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        assert_eq!(
            Tensor::load(&gguf, "bias").err(),
            Some(TensorError::Missing(String::from("bias")))
        );
    }

    #[test]
    fn rejects_rows_that_do_not_fill_blocks() {
        let bytes = model(&[16, 2], 2, &q4_0_data()[..18]);
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        assert_eq!(
            Tensor::load(&gguf, "weight").err(),
            Some(TensorError::Layout(String::from("weight")))
        );
    }

    #[test]
    fn rejects_rows_past_the_end() {
        let bytes = model(&[32, 2], 2, &q4_0_data());
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        let tensor = Tensor::load(&gguf, "weight").expect("load");
        assert_eq!(
            tensor.dot_row(2, &[0f32; 32]).err(),
            Some(TensorError::RowOutOfRange { index: 2, rows: 2 })
        );
        assert_eq!(
            tensor.dequantize_row(2, &mut [0f32; 32]).err(),
            Some(TensorError::RowOutOfRange { index: 2, rows: 2 })
        );
    }

    #[test]
    fn rows_reports_overflow_without_panicking() {
        let tensor = Tensor {
            name: String::from("bad"),
            kind: TensorType::F32,
            stored_kind: TensorType::F32,
            dims: alloc::vec![1, u64::MAX, 2],
            data: Cow::Borrowed(&[]),
        };
        assert_eq!(tensor.rows(), None);
        assert_eq!(tensor.elements(), 0);
    }

    #[test]
    fn weights_container_finds_tensors() {
        let bytes = model(&[32, 2], 2, &q4_0_data());
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        let weights = Weights::load(&gguf).expect("load");
        assert_eq!(weights.len(), 1);
        assert!(!weights.is_empty());
        assert!(weights.has("weight"));
        assert!(!weights.has("bias"));
        assert_eq!(weights.get("weight").expect("get").rows(), Some(2));
        assert_eq!(
            weights.get("bias").err(),
            Some(TensorError::Missing(String::from("bias")))
        );
    }
}
