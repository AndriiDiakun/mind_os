mod reader;
mod types;
mod value;

pub use types::{file_type_name, BlockLayout, MetaType, TensorType};
pub use value::MetaValue;

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::source::TensorSource;
use reader::Cursor;

pub const DEFAULT_ALIGNMENT: u64 = 32;
pub const MAX_DIMENSIONS: usize = 4;

const MAGIC: u32 = 0x4655_4747;
const MAX_STRING_BYTES: u64 = 1 << 20;
const MAX_ARRAY_ELEMENTS: u64 = 1 << 20;
const MAX_TENSORS: u64 = 1 << 12;
const MAX_METADATA: u64 = 1 << 12;
const MIN_TENSOR_RECORD_BYTES: u64 = 32;
const MIN_METADATA_RECORD_BYTES: u64 = 12;
const MAX_DEPTH: u8 = 4;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum GgufError {
    Source,
    Truncated,
    Magic,
    Version(u32),
    UnknownValueType(u32),
    UnknownTensorType(u32),
    TooManyTensors(u64),
    TooManyMetadata(u64),
    TooManyDimensions(u32),
    TooManyElements(u64),
    NestedTooDeep,
    StringTooLong(u64),
    InvalidUtf8,
    NotAnArray,
    ArrayElement { expected: MetaType, found: MetaType },
    BadAlignment(u64),
    ZeroDimension(String),
    TensorSizeOverflow(String),
    IncompatibleTensorLayout(String),
    TensorDataOutOfRange(String),
    SplitModel(u64),
}

impl fmt::Display for GgufError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source => write!(f, "cannot read the model file"),
            Self::Truncated => write!(f, "unexpected end of model file"),
            Self::Magic => write!(f, "file is not a GGUF model"),
            Self::Version(version) => write!(f, "unsupported GGUF version {version}"),
            Self::UnknownValueType(id) => write!(f, "unknown metadata type {id}"),
            Self::UnknownTensorType(id) => write!(f, "unknown tensor type {id}"),
            Self::TooManyTensors(count) => write!(f, "implausible tensor count {count}"),
            Self::TooManyMetadata(count) => write!(f, "implausible metadata count {count}"),
            Self::TooManyDimensions(count) => write!(f, "implausible tensor rank {count}"),
            Self::TooManyElements(count) => write!(f, "implausible array length {count}"),
            Self::NestedTooDeep => write!(f, "metadata arrays nested too deeply"),
            Self::StringTooLong(length) => write!(f, "string of {length} bytes exceeds the limit"),
            Self::InvalidUtf8 => write!(f, "string is not valid UTF-8"),
            Self::NotAnArray => write!(f, "metadata value is not an array"),
            Self::ArrayElement { expected, found } => write!(
                f,
                "array holds {} elements, expected {}",
                found.name(),
                expected.name()
            ),
            Self::BadAlignment(alignment) => write!(f, "invalid alignment {alignment}"),
            Self::ZeroDimension(name) => write!(f, "tensor {name} has a zero dimension"),
            Self::TensorSizeOverflow(name) => write!(f, "tensor {name} size overflows"),
            Self::IncompatibleTensorLayout(name) => {
                write!(f, "tensor {name} does not fill whole blocks")
            }
            Self::TensorDataOutOfRange(name) => {
                write!(f, "tensor {name} points outside the file")
            }
            Self::SplitModel(parts) => write!(
                f,
                "model is split into {parts} files, single-file GGUF is required"
            ),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Metadata {
    pub key: String,
    pub value: MetaValue,
}

#[derive(Clone, Debug)]
pub struct TensorInfo {
    pub name: String,
    pub dims: [u64; MAX_DIMENSIONS],
    pub dimension_count: u8,
    pub kind: TensorType,
    pub offset: u64,
}

impl TensorInfo {
    pub fn dimensions(&self) -> &[u64] {
        &self.dims[..self.dimension_count as usize]
    }

    pub fn elements(&self) -> Option<u64> {
        self.dimensions().iter().try_fold(1u64, |total, &dim| {
            if dim == 0 {
                None
            } else {
                total.checked_mul(dim)
            }
        })
    }

    pub fn byte_len(&self) -> Option<u64> {
        let elements = self.elements()?;
        let layout = self.kind.layout();
        let blocks = elements.checked_add(layout.elements - 1)? / layout.elements;
        blocks.checked_mul(layout.bytes)
    }

    pub fn is_layout_compatible(&self) -> bool {
        match self.elements() {
            Some(elements) => elements % self.kind.layout().elements == 0,
            None => false,
        }
    }
}

pub struct Gguf<S> {
    source: S,
    version: u32,
    alignment: u64,
    data_offset: u64,
    metadata: Vec<Metadata>,
    tensors: Vec<TensorInfo>,
}

impl<S: TensorSource> Gguf<S> {
    pub fn open(source: S) -> Result<Self, GgufError> {
        let mut cursor = Cursor::new(&source);

        if cursor.read_u32()? != MAGIC {
            return Err(GgufError::Magic);
        }
        let version = cursor.read_u32()?;
        if !(1..=3).contains(&version) {
            return Err(GgufError::Version(version));
        }
        let tensor_count = cursor.read_u64()?;
        let metadata_count = cursor.read_u64()?;
        if tensor_count > MAX_TENSORS {
            return Err(GgufError::TooManyTensors(tensor_count));
        }
        if metadata_count > MAX_METADATA {
            return Err(GgufError::TooManyMetadata(metadata_count));
        }
        let source_len = source.len();
        if metadata_count > source_len / MIN_METADATA_RECORD_BYTES
            || tensor_count > source_len / MIN_TENSOR_RECORD_BYTES
        {
            return Err(GgufError::Truncated);
        }

        let mut metadata = Vec::with_capacity(metadata_count as usize);
        for _ in 0..metadata_count {
            let key = cursor.read_string(MAX_STRING_BYTES)?;
            let type_id = cursor.read_u32()?;
            let kind = MetaType::from_id(type_id).ok_or(GgufError::UnknownValueType(type_id))?;
            let value = read_value(&mut cursor, kind, 0)?;
            metadata.push(Metadata { key, value });
        }

        let mut tensors = Vec::with_capacity(tensor_count as usize);
        for _ in 0..tensor_count {
            let name = cursor.read_string(MAX_STRING_BYTES)?;
            let dimension_count = cursor.read_u32()?;
            if dimension_count == 0 || dimension_count as usize > MAX_DIMENSIONS {
                return Err(GgufError::TooManyDimensions(dimension_count));
            }
            let mut dims = [0u64; MAX_DIMENSIONS];
            for dim in dims.iter_mut().take(dimension_count as usize) {
                *dim = cursor.read_u64()?;
            }
            if dims[..dimension_count as usize].contains(&0) {
                return Err(GgufError::ZeroDimension(name));
            }
            let type_id = cursor.read_u32()?;
            let kind = TensorType::from_id(type_id).ok_or(GgufError::UnknownTensorType(type_id))?;
            let offset = cursor.read_u64()?;
            tensors.push(TensorInfo {
                name,
                dims,
                dimension_count: dimension_count as u8,
                kind,
                offset,
            });
        }

        let alignment = metadata
            .iter()
            .find(|entry| entry.key == "general.alignment")
            .and_then(|entry| entry.value.as_u64())
            .unwrap_or(DEFAULT_ALIGNMENT);
        if !alignment.is_power_of_two() {
            return Err(GgufError::BadAlignment(alignment));
        }

        let data_offset =
            align_up(cursor.position(), alignment).ok_or(GgufError::BadAlignment(alignment))?;
        if data_offset > source.len() {
            return Err(GgufError::Truncated);
        }

        let gguf = Self {
            source,
            version,
            alignment,
            data_offset,
            metadata,
            tensors,
        };
        gguf.validate()?;
        Ok(gguf)
    }

    fn validate(&self) -> Result<(), GgufError> {
        if let Some(parts) = self.find_u64("split.count") {
            if parts > 1 {
                return Err(GgufError::SplitModel(parts));
            }
        }

        let file_len = self.source.len();
        for tensor in &self.tensors {
            let bytes = tensor
                .byte_len()
                .ok_or_else(|| GgufError::TensorSizeOverflow(tensor.name.clone()))?;
            if !tensor.is_layout_compatible() {
                return Err(GgufError::IncompatibleTensorLayout(tensor.name.clone()));
            }
            let end = self
                .data_offset
                .checked_add(tensor.offset)
                .and_then(|start| start.checked_add(bytes))
                .ok_or_else(|| GgufError::TensorDataOutOfRange(tensor.name.clone()))?;
            if end > file_len {
                return Err(GgufError::TensorDataOutOfRange(tensor.name.clone()));
            }
        }
        Ok(())
    }

    pub fn source(&self) -> &S {
        &self.source
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn alignment(&self) -> u64 {
        self.alignment
    }

    pub fn data_offset(&self) -> u64 {
        self.data_offset
    }

    pub fn data_len(&self) -> u64 {
        self.source.len().saturating_sub(self.data_offset)
    }

    pub fn metadata(&self) -> &[Metadata] {
        &self.metadata
    }

    pub fn find(&self, key: &str) -> Option<&MetaValue> {
        self.metadata
            .iter()
            .find(|entry| entry.key == key)
            .map(|entry| &entry.value)
    }

    pub fn find_str(&self, key: &str) -> Option<&str> {
        self.find(key).and_then(MetaValue::as_str)
    }

    pub fn find_u64(&self, key: &str) -> Option<u64> {
        self.find(key).and_then(MetaValue::as_u64)
    }

    pub fn find_f64(&self, key: &str) -> Option<f64> {
        self.find(key).and_then(MetaValue::as_f64)
    }

    pub fn tensors(&self) -> &[TensorInfo] {
        &self.tensors
    }

    pub fn tensor(&self, name: &str) -> Option<&TensorInfo> {
        self.tensors.iter().find(|tensor| tensor.name == name)
    }

    pub fn tensor_data_offset(&self, tensor: &TensorInfo) -> u64 {
        self.data_offset + tensor.offset
    }

    pub fn read_tensor_into(&self, tensor: &TensorInfo, buf: &mut [u8]) -> Result<(), GgufError> {
        let bytes = tensor
            .byte_len()
            .ok_or_else(|| GgufError::TensorSizeOverflow(tensor.name.clone()))?;
        if buf.len() as u64 != bytes {
            return Err(GgufError::TensorDataOutOfRange(tensor.name.clone()));
        }
        self.source
            .read_at(self.tensor_data_offset(tensor), buf)
            .map_err(|_| GgufError::Source)
    }

    pub fn read_tensor_vec(&self, tensor: &TensorInfo) -> Result<Vec<u8>, GgufError> {
        let bytes = tensor
            .byte_len()
            .ok_or_else(|| GgufError::TensorSizeOverflow(tensor.name.clone()))?;
        let mut buffer = alloc::vec![0u8; bytes as usize];
        self.read_tensor_into(tensor, &mut buffer)?;
        Ok(buffer)
    }

    pub fn string_array(&self, value: &MetaValue) -> Result<Vec<String>, GgufError> {
        let (elem, len, data) = array_layout(value)?;
        if elem != MetaType::Str {
            return Err(GgufError::ArrayElement {
                expected: MetaType::Str,
                found: elem,
            });
        }
        let mut cursor = Cursor::new(&self.source);
        cursor.seek(data)?;
        let mut out = Vec::with_capacity(len.min(1024) as usize);
        for _ in 0..len {
            out.push(cursor.read_string(MAX_STRING_BYTES)?);
        }
        Ok(out)
    }

    pub fn int32_array(&self, value: &MetaValue) -> Result<Vec<i32>, GgufError> {
        let (elem, len, data) = array_layout(value)?;
        if elem != MetaType::I32 {
            return Err(GgufError::ArrayElement {
                expected: MetaType::I32,
                found: elem,
            });
        }
        let mut cursor = Cursor::new(&self.source);
        cursor.seek(data)?;
        let mut out = Vec::with_capacity(len.min(1024) as usize);
        for _ in 0..len {
            out.push(cursor.read_i32()?);
        }
        Ok(out)
    }

    pub fn f32_array(&self, value: &MetaValue) -> Result<Vec<f32>, GgufError> {
        let (elem, len, data) = array_layout(value)?;
        if elem != MetaType::F32 {
            return Err(GgufError::ArrayElement {
                expected: MetaType::F32,
                found: elem,
            });
        }
        let mut cursor = Cursor::new(&self.source);
        cursor.seek(data)?;
        let mut out = Vec::with_capacity(len.min(1024) as usize);
        for _ in 0..len {
            out.push(cursor.read_f32()?);
        }
        Ok(out)
    }
}

fn array_layout(value: &MetaValue) -> Result<(MetaType, u64, u64), GgufError> {
    match value {
        MetaValue::Array { elem, len, data } => Ok((*elem, *len, *data)),
        _ => Err(GgufError::NotAnArray),
    }
}

impl<'a> Gguf<&'a [u8]> {
    pub fn tensor_bytes(&self, tensor: &TensorInfo) -> Result<&'a [u8], GgufError> {
        let bytes = tensor
            .byte_len()
            .ok_or_else(|| GgufError::TensorSizeOverflow(tensor.name.clone()))?;
        let start = usize::try_from(self.tensor_data_offset(tensor))
            .map_err(|_| GgufError::TensorDataOutOfRange(tensor.name.clone()))?;
        let len = usize::try_from(bytes)
            .map_err(|_| GgufError::TensorSizeOverflow(tensor.name.clone()))?;
        let end = start
            .checked_add(len)
            .ok_or_else(|| GgufError::TensorDataOutOfRange(tensor.name.clone()))?;
        let source: &'a [u8] = self.source;
        source
            .get(start..end)
            .ok_or_else(|| GgufError::TensorDataOutOfRange(tensor.name.clone()))
    }
}

fn align_up(value: u64, alignment: u64) -> Option<u64> {
    let remainder = value % alignment;
    if remainder == 0 {
        Some(value)
    } else {
        value.checked_add(alignment - remainder)
    }
}

fn read_value<S: TensorSource + ?Sized>(
    cursor: &mut Cursor<'_, S>,
    kind: MetaType,
    depth: u8,
) -> Result<MetaValue, GgufError> {
    if depth > MAX_DEPTH {
        return Err(GgufError::NestedTooDeep);
    }
    Ok(match kind {
        MetaType::U8 => MetaValue::U8(cursor.read_u8()?),
        MetaType::I8 => MetaValue::I8(cursor.read_i8()?),
        MetaType::U16 => MetaValue::U16(cursor.read_u16()?),
        MetaType::I16 => MetaValue::I16(cursor.read_i16()?),
        MetaType::U32 => MetaValue::U32(cursor.read_u32()?),
        MetaType::I32 => MetaValue::I32(cursor.read_i32()?),
        MetaType::F32 => MetaValue::F32(cursor.read_f32()?),
        MetaType::Bool => MetaValue::Bool(cursor.read_bool()?),
        MetaType::Str => MetaValue::Str(cursor.read_string(MAX_STRING_BYTES)?),
        MetaType::U64 => MetaValue::U64(cursor.read_u64()?),
        MetaType::I64 => MetaValue::I64(cursor.read_i64()?),
        MetaType::F64 => MetaValue::F64(cursor.read_f64()?),
        MetaType::Array => {
            let type_id = cursor.read_u32()?;
            let elem = MetaType::from_id(type_id).ok_or(GgufError::UnknownValueType(type_id))?;
            let len = cursor.read_u64()?;
            if len > MAX_ARRAY_ELEMENTS {
                return Err(GgufError::TooManyElements(len));
            }
            let data = cursor.position();
            skip_array(cursor, elem, len, depth + 1)?;
            MetaValue::Array { elem, len, data }
        }
    })
}

fn skip_array<S: TensorSource + ?Sized>(
    cursor: &mut Cursor<'_, S>,
    elem: MetaType,
    len: u64,
    depth: u8,
) -> Result<(), GgufError> {
    if depth > MAX_DEPTH {
        return Err(GgufError::NestedTooDeep);
    }
    match elem {
        MetaType::Str => {
            for _ in 0..len {
                let bytes = cursor.read_u64()?;
                cursor.skip(bytes)?;
            }
            Ok(())
        }
        MetaType::Array => {
            for _ in 0..len {
                let type_id = cursor.read_u32()?;
                let inner =
                    MetaType::from_id(type_id).ok_or(GgufError::UnknownValueType(type_id))?;
                let inner_len = cursor.read_u64()?;
                if inner_len > MAX_ARRAY_ELEMENTS {
                    return Err(GgufError::TooManyElements(inner_len));
                }
                skip_array(cursor, inner, inner_len, depth + 1)?;
            }
            Ok(())
        }
        fixed => {
            let size = match fixed.fixed_size() {
                Some(size) => size,
                None => return Err(GgufError::NestedTooDeep),
            };
            let bytes = len
                .checked_mul(size)
                .ok_or(GgufError::TooManyElements(len))?;
            cursor.skip(bytes)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn push_str(out: &mut Vec<u8>, value: &str) {
        out.extend_from_slice(&(value.len() as u64).to_le_bytes());
        out.extend_from_slice(value.as_bytes());
    }

    fn header(out: &mut Vec<u8>, tensors: u64, metadata: u64) {
        out.extend_from_slice(&MAGIC.to_le_bytes());
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&tensors.to_le_bytes());
        out.extend_from_slice(&metadata.to_le_bytes());
    }

    fn minimal() -> Vec<u8> {
        let mut out = Vec::new();
        header(&mut out, 1, 1);
        push_str(&mut out, "general.alignment");
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&32u32.to_le_bytes());
        push_str(&mut out, "weight");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&2u64.to_le_bytes());
        out.extend_from_slice(&2u64.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        while out.len() % 32 != 0 {
            out.push(0);
        }
        out.extend_from_slice(&[1u8; 16]);
        out
    }

    #[test]
    fn parses_minimal_file() {
        let bytes = minimal();
        let gguf = Gguf::open(bytes.as_slice()).expect("parse");
        assert_eq!(gguf.version(), 3);
        assert_eq!(gguf.alignment(), 32);
        assert_eq!(gguf.data_offset() % 32, 0);
        assert_eq!(gguf.tensors().len(), 1);
        assert_eq!(gguf.metadata().len(), 1);

        let tensor = gguf.tensor("weight").expect("tensor");
        assert_eq!(tensor.dimensions(), &[2, 2]);
        assert_eq!(tensor.elements(), Some(4));
        assert_eq!(tensor.byte_len(), Some(16));
        assert_eq!(
            gguf.read_tensor_vec(tensor).expect("read"),
            alloc::vec![1u8; 16]
        );
    }

    #[test]
    fn rejects_foreign_file() {
        let mut bytes = minimal();
        bytes[0] = b'X';
        assert_eq!(Gguf::open(bytes.as_slice()).err(), Some(GgufError::Magic));
    }

    #[test]
    fn rejects_truncated_file() {
        let bytes = minimal();
        let cut = &bytes[..bytes.len() - 1];
        assert!(Gguf::open(cut).is_err());
    }

    #[test]
    fn rejects_zero_dimension_tensors() {
        let mut out = Vec::new();
        header(&mut out, 1, 0);
        push_str(&mut out, "weight");
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&u64::MAX.to_le_bytes());
        out.extend_from_slice(&2u64.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        assert_eq!(
            Gguf::open(out.as_slice()).err(),
            Some(GgufError::ZeroDimension(String::from("weight")))
        );
    }

    #[test]
    fn rejects_tensor_past_end() {
        let mut bytes = minimal();
        bytes.truncate(bytes.len() - 16);
        let error = Gguf::open(bytes.as_slice()).err().expect("error");
        assert_eq!(
            error,
            GgufError::TensorDataOutOfRange(String::from("weight"))
        );
    }

    #[test]
    fn reads_string_array_lazily() {
        let mut out = Vec::new();
        header(&mut out, 1, 1);
        push_str(&mut out, "tokenizer.ggml.tokens");
        out.extend_from_slice(&9u32.to_le_bytes());
        out.extend_from_slice(&8u32.to_le_bytes());
        out.extend_from_slice(&3u64.to_le_bytes());
        push_str(&mut out, "a");
        push_str(&mut out, "b");
        push_str(&mut out, "c");
        push_str(&mut out, "weight");
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&1u64.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        while out.len() % 32 != 0 {
            out.push(0);
        }
        out.extend_from_slice(&[0u8; 4]);

        let gguf = Gguf::open(out.as_slice()).expect("parse");
        let value = gguf.find("tokenizer.ggml.tokens").expect("tokens");
        assert_eq!(value.as_array().map(|(_, len, _)| len), Some(3));
        let tokens = gguf.string_array(value).expect("array");
        assert_eq!(
            tokens,
            alloc::vec![String::from("a"), String::from("b"), String::from("c")]
        );
    }

    #[test]
    fn rejects_split_models() {
        let mut out = Vec::new();
        header(&mut out, 0, 1);
        push_str(&mut out, "split.count");
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&3u32.to_le_bytes());
        while out.len() % 32 != 0 {
            out.push(0);
        }
        let error = Gguf::open(out.as_slice()).err().expect("error");
        assert_eq!(error, GgufError::SplitModel(3));
    }

    #[test]
    fn alignment_rounds_up() {
        assert_eq!(align_up(0, 32), Some(0));
        assert_eq!(align_up(1, 32), Some(32));
        assert_eq!(align_up(32, 32), Some(32));
        assert_eq!(align_up(33, 32), Some(64));
        assert_eq!(align_up(u64::MAX, 32), None);
    }

    #[test]
    fn rejects_huge_metadata_array() {
        let mut out = Vec::new();
        header(&mut out, 0, 1);
        push_str(&mut out, "bad");
        out.extend_from_slice(&9u32.to_le_bytes());
        out.extend_from_slice(&8u32.to_le_bytes());
        out.extend_from_slice(&(MAX_ARRAY_ELEMENTS + 1).to_le_bytes());
        assert_eq!(
            Gguf::open(out.as_slice()).err(),
            Some(GgufError::TooManyElements(MAX_ARRAY_ELEMENTS + 1))
        );
    }

    #[test]
    fn rejects_implausible_counts_and_tiny_files() {
        let mut huge_tensors = Vec::new();
        header(&mut huge_tensors, 1 << 20, 0);
        assert_eq!(
            Gguf::open(huge_tensors.as_slice()).err(),
            Some(GgufError::TooManyTensors(1 << 20))
        );
        let mut huge_metadata = Vec::new();
        header(&mut huge_metadata, 0, 1 << 16);
        assert_eq!(
            Gguf::open(huge_metadata.as_slice()).err(),
            Some(GgufError::TooManyMetadata(1 << 16))
        );
        let mut tiny = Vec::new();
        header(&mut tiny, 1, 0);
        assert_eq!(
            Gguf::open(tiny.as_slice()).err(),
            Some(GgufError::Truncated)
        );
    }
}
