use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mindlm_core::gguf::{Gguf, TensorInfo};
use mindlm_core::quant::dequantize;
use mindlm_core::source::TensorSource;

use crate::format::size_text;
use crate::load;
use mindlm_core::crc32::Crc32;

const CHUNK_BYTES: usize = 1 << 20;

pub struct Options {
    pub all: bool,
    pub tensor: Option<String>,
    pub raw: Option<PathBuf>,
}

struct Stats {
    elements: u64,
    min: f32,
    max: f32,
    sum: f64,
    squares: f64,
    crc: u32,
}

impl Stats {
    fn mean(&self) -> f64 {
        if self.elements == 0 {
            0.0
        } else {
            self.sum / self.elements as f64
        }
    }

    fn rms(&self) -> f64 {
        if self.elements == 0 {
            0.0
        } else {
            (self.squares / self.elements as f64).sqrt()
        }
    }
}

pub fn run(path: &Path, options: &Options) -> ExitCode {
    let gguf = match load::open(path) {
        Ok(gguf) => gguf,
        Err(code) => return code,
    };

    let result = if options.all {
        print_all(&gguf)
    } else {
        let Some(name) = options.tensor.as_deref() else {
            eprintln!("give a tensor name or --all");
            return ExitCode::from(2);
        };
        print_one(&gguf, name, options.raw.as_deref())
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(1)
        }
    }
}

fn print_all<S: TensorSource>(gguf: &Gguf<S>) -> Result<(), String> {
    for tensor in gguf.tensors() {
        let stats = measure(gguf, tensor, None)?;
        println!(
            "{}\t{}\t{}\t{:.9e}\t{:.9e}\t{:.9e}\t{:.9e}\t{:08x}",
            tensor.name,
            tensor.kind.name(),
            stats.elements,
            stats.min,
            stats.max,
            stats.mean(),
            stats.rms(),
            stats.crc
        );
    }
    Ok(())
}

fn print_one<S: TensorSource>(
    gguf: &Gguf<S>,
    name: &str,
    raw: Option<&Path>,
) -> Result<(), String> {
    let tensor = gguf
        .tensor(name)
        .ok_or_else(|| format!("tensor {name} is not in the model"))?;
    let stats = measure(gguf, tensor, raw)?;
    let layout = tensor.kind.layout();
    let bytes = tensor.byte_len().unwrap_or(0);

    println!("tensor     : {}", tensor.name);
    println!("type       : {}", tensor.kind.name());
    println!("dims       : {}", dimensions(tensor));
    println!("elements   : {}", stats.elements);
    println!(
        "blocks     : {} x {} B = {}",
        stats.elements.div_ceil(layout.elements),
        layout.bytes,
        size_text(bytes)
    );
    println!("min        : {:.9e}", stats.min);
    println!("max        : {:.9e}", stats.max);
    println!("mean       : {:.9e}", stats.mean());
    println!("rms        : {:.9e}", stats.rms());
    println!("crc32      : {:08x}", stats.crc);
    if let Some(path) = raw {
        println!(
            "written    : {} ({})",
            path.display(),
            size_text(stats.elements * 4)
        );
    }
    Ok(())
}

fn measure<S: TensorSource>(
    gguf: &Gguf<S>,
    tensor: &TensorInfo,
    raw: Option<&Path>,
) -> Result<Stats, String> {
    let layout = tensor.kind.layout();
    let block_bytes = layout.bytes as usize;
    let block_elements = layout.elements as usize;
    let bytes = tensor
        .byte_len()
        .ok_or_else(|| format!("tensor {} has no byte size", tensor.name))?;
    let blocks = (bytes / block_bytes as u64) as usize;
    let per_chunk = (CHUNK_BYTES / block_bytes).max(1);

    let mut source = vec![0u8; per_chunk * block_bytes];
    let mut values = vec![0f32; per_chunk * block_elements];
    let mut output = match raw {
        Some(path) => {
            Some(BufWriter::new(File::create(path).map_err(|error| {
                format!("cannot create {}: {error}", path.display())
            })?))
        }
        None => None,
    };

    let mut crc = Crc32::new();
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    let mut sum = 0f64;
    let mut squares = 0f64;

    let base = gguf.tensor_data_offset(tensor);
    let mut done = 0usize;
    while done < blocks {
        let count = (blocks - done).min(per_chunk);
        let chunk_bytes = count * block_bytes;
        let chunk_elements = count * block_elements;
        gguf.source()
            .read_at(
                base + (done * block_bytes) as u64,
                &mut source[..chunk_bytes],
            )
            .map_err(|error| format!("cannot read {}: {error:?}", tensor.name))?;
        dequantize(
            tensor.kind,
            &source[..chunk_bytes],
            &mut values[..chunk_elements],
        )
        .map_err(|error| format!("cannot decode {}: {error}", tensor.name))?;

        for &value in &values[..chunk_elements] {
            if value < min {
                min = value;
            }
            if value > max {
                max = value;
            }
            let wide = value as f64;
            sum += wide;
            squares += wide * wide;
            crc.update(&value.to_le_bytes());
        }
        if let Some(file) = output.as_mut() {
            for &value in &values[..chunk_elements] {
                file.write_all(&value.to_le_bytes())
                    .map_err(|error| format!("cannot write raw values: {error}"))?;
            }
        }
        done += count;
    }
    if let Some(mut file) = output {
        file.flush()
            .map_err(|error| format!("cannot flush raw values: {error}"))?;
    }

    let elements = (blocks * block_elements) as u64;
    Ok(Stats {
        elements,
        min,
        max,
        sum,
        squares,
        crc: crc.finish(),
    })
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
