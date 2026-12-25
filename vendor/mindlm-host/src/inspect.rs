use std::path::Path;
use std::process::ExitCode;

use mindlm_core::gguf::{file_type_name, Gguf, MetaValue, TensorInfo, TensorType};
use mindlm_core::source::TensorSource;

use crate::format::size_text;
use crate::load;

const KEY_WIDTH: usize = 44;
const NAME_WIDTH: usize = 40;
const DIMS_WIDTH: usize = 20;
const TYPE_WIDTH: usize = 7;
const VALUE_WIDTH: usize = 13;
const PREVIEW_HEAD: usize = 8;
const PREVIEW_TAIL: usize = 4;

pub fn run(path: &Path, verbose: bool) -> ExitCode {
    let gguf = match load::open(path) {
        Ok(gguf) => gguf,
        Err(code) => return code,
    };
    print_model(path, &gguf, verbose);
    ExitCode::SUCCESS
}

fn print_model<S: TensorSource>(path: &Path, gguf: &Gguf<S>, verbose: bool) {
    line("model", path.display());
    line("size", size_text(gguf.source().len()));
    line("format", format_args!("GGUF v{}", gguf.version()));
    if let Some(architecture) = gguf.find_str("general.architecture") {
        line("architecture", architecture);
    }
    if let Some(name) = gguf.find_str("general.name") {
        line("name", name);
    }
    if let Some(file_type) = gguf.find_u64("general.file_type") {
        let label = file_type_name(file_type).unwrap_or("unknown");
        line("file type", format_args!("{label} ({file_type})"));
    }
    line("alignment", gguf.alignment());
    line("metadata", format_args!("{} keys", gguf.metadata().len()));
    line("tensors", gguf.tensors().len());
    line("data start", gguf.data_offset());
    line("data size", size_text(gguf.data_len()));

    let used = gguf
        .tensors()
        .iter()
        .filter_map(TensorInfo::byte_len)
        .sum::<u64>();
    line(
        "accounted",
        format_args!(
            "{} of {}, gap {}",
            size_text(used),
            size_text(gguf.data_len()),
            gguf.data_len().saturating_sub(used)
        ),
    );

    print_metadata(gguf);
    print_tensors(gguf, verbose);
}

fn print_metadata<S: TensorSource>(gguf: &Gguf<S>) {
    println!();
    println!("metadata");
    for entry in gguf.metadata() {
        println!("  {:KEY_WIDTH$}  {}", entry.key, render_value(&entry.value));
    }
}

fn print_tensors<S: TensorSource>(gguf: &Gguf<S>, verbose: bool) {
    println!();
    println!("quantization mix");
    let mut kinds: Vec<(TensorType, u32, u64)> = Vec::new();
    for tensor in gguf.tensors() {
        let bytes = tensor.byte_len().unwrap_or(0);
        match kinds.iter_mut().find(|(kind, _, _)| *kind == tensor.kind) {
            Some((_, count, total)) => {
                *count += 1;
                *total += bytes;
            }
            None => kinds.push((tensor.kind, 1, bytes)),
        }
    }
    kinds.sort_by(|left, right| right.2.cmp(&left.2));
    for (kind, count, bytes) in &kinds {
        println!(
            "  {:TYPE_WIDTH$}  {:>4} tensors  {:>VALUE_WIDTH$}",
            kind.name(),
            count,
            size_text(*bytes)
        );
    }

    println!();
    println!("tensors");
    print_tensor_header();
    let tensors = gguf.tensors();
    if verbose || tensors.len() <= PREVIEW_HEAD + PREVIEW_TAIL {
        for tensor in tensors {
            print_tensor(tensor);
        }
    } else {
        for tensor in tensors.iter().take(PREVIEW_HEAD) {
            print_tensor(tensor);
        }
        println!(
            "  … {} more, use --tensors",
            tensors.len() - PREVIEW_HEAD - PREVIEW_TAIL
        );
        for tensor in tensors.iter().skip(tensors.len() - PREVIEW_TAIL) {
            print_tensor(tensor);
        }
    }
    let total = tensors.iter().filter_map(TensorInfo::byte_len).sum::<u64>();
    println!("  total {total} bytes");
}

fn print_tensor_header() {
    println!(
        "  {:NAME_WIDTH$}  {:>DIMS_WIDTH$}  {:TYPE_WIDTH$}  {:>VALUE_WIDTH$}  {:>VALUE_WIDTH$}",
        "name", "dims", "type", "bytes", "offset"
    );
}

fn print_tensor(tensor: &TensorInfo) {
    println!(
        "  {:NAME_WIDTH$}  {:>DIMS_WIDTH$}  {:TYPE_WIDTH$}  {:>VALUE_WIDTH$}  {:>VALUE_WIDTH$}",
        tensor.name,
        dimensions(tensor),
        tensor.kind.name(),
        tensor.byte_len().unwrap_or(0),
        tensor.offset
    );
}

fn dimensions(tensor: &TensorInfo) -> String {
    let mut out = String::new();
    for (index, dim) in tensor.dimensions().iter().enumerate() {
        if index > 0 {
            out.push('x');
        }
        out.push_str(&dim.to_string());
    }
    out
}

fn render_value(value: &MetaValue) -> String {
    match value {
        MetaValue::Str(text) => {
            if text.chars().count() > 72 {
                let short: String = text.chars().take(72).collect();
                format!("{short:?}…")
            } else {
                format!("{text:?}")
            }
        }
        MetaValue::Array { elem, len, .. } => format!("[{}; {len}]", elem.name()),
        MetaValue::Bool(flag) => flag.to_string(),
        MetaValue::U8(number) => number.to_string(),
        MetaValue::I8(number) => number.to_string(),
        MetaValue::U16(number) => number.to_string(),
        MetaValue::I16(number) => number.to_string(),
        MetaValue::U32(number) => number.to_string(),
        MetaValue::I32(number) => number.to_string(),
        MetaValue::F32(number) => number.to_string(),
        MetaValue::U64(number) => number.to_string(),
        MetaValue::I64(number) => number.to_string(),
        MetaValue::F64(number) => number.to_string(),
    }
}

fn line(label: &str, value: impl std::fmt::Display) {
    println!("{label:12} : {value}");
}
