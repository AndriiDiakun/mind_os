use std::path::Path;
use std::process::ExitCode;

use mindlm_core::quant::backend;
use mindlm_core::tensor::Tensor;

use crate::format::size_text;
use crate::load;

pub struct Options {
    pub name: String,
    pub row: usize,
    pub rows: Option<usize>,
}

pub fn run(path: &Path, options: &Options) -> ExitCode {
    if options.name.is_empty() {
        eprintln!("give a tensor name");
        return ExitCode::from(2);
    }
    eprintln!("backend    : {}", backend());
    let gguf = match load::open(path) {
        Ok(gguf) => gguf,
        Err(code) => return code,
    };
    let tensor = match Tensor::load(&gguf, &options.name) {
        Ok(tensor) => tensor,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };

    match options.rows {
        Some(count) => print_rows(&tensor, count),
        None => print_row(&tensor, options.row),
    }
}

fn print_rows(tensor: &Tensor, count: usize) -> ExitCode {
    let input = input_vector(tensor.row_len());
    for index in 0..count.min(tensor.rows().unwrap_or(0)) {
        match tensor.dot_row(index, &input) {
            Ok(value) => println!("{index}\t{value:.9e}"),
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(1);
            }
        }
    }
    ExitCode::SUCCESS
}

fn print_row(tensor: &Tensor, index: usize) -> ExitCode {
    let input = input_vector(tensor.row_len());
    let dot = match tensor.dot_row(index, &input) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(1);
        }
    };
    let mut values = vec![0f32; tensor.row_len()];
    if let Err(error) = tensor.dequantize_row(index, &mut values) {
        eprintln!("{error}");
        return ExitCode::from(1);
    }
    let naive = values
        .iter()
        .zip(&input)
        .fold(0f32, |acc, (weight, value)| acc + weight * value);
    let delta = (dot - naive).abs();
    let matched = delta <= 1e-4 * (1.0 + naive.abs());

    println!("tensor     : {}", tensor.name());
    println!("type       : {}", tensor.stored_kind().name());
    if tensor.kind() != tensor.stored_kind() {
        println!("compute    : {}", tensor.kind().name());
    }
    println!("dims       : {}", dims_text(tensor.dims()));
    println!("elements   : {}", tensor.elements());
    println!("rows       : {}", tensor.rows().unwrap_or(0));
    println!("row bytes  : {}", tensor.row_bytes());
    println!("stored     : {}", size_text(tensor.bytes().len() as u64));
    println!("row        : {index}");
    println!("dot        : {dot:.9e}");
    println!("naive      : {naive:.9e}");
    println!("delta      : {delta:.3e}");
    println!("match      : {}", if matched { "yes" } else { "no" });

    if matched {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn input_vector(len: usize) -> Vec<f32> {
    (0..len)
        .map(|index| ((index % 17) as f32 - 8.0) * 0.125)
        .collect()
}

fn dims_text(dims: &[u64]) -> String {
    let mut out = String::new();
    for (index, dim) in dims.iter().enumerate() {
        if index > 0 {
            out.push('x');
        }
        out.push_str(&dim.to_string());
    }
    out
}
