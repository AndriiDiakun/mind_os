use std::hint::black_box;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use mindlm_core::gguf::TensorType;
use mindlm_core::quant::{backend, dot_rows, set_int8_kinds};

const ROW_ELEMENTS: usize = 256;
const DEFAULT_MIB: usize = 128;
const DEFAULT_RUNS: usize = 5;
const DEFAULT_PASSES: usize = 4;
const WARMUP: usize = 1;

const KINDS: [(&str, TensorType); 5] = [
    ("q4_0", TensorType::Q4_0),
    ("q5_0", TensorType::Q5_0),
    ("q8_0", TensorType::Q8_0),
    ("q4_k", TensorType::Q4K),
    ("q6_k", TensorType::Q6K),
];

pub struct Options {
    kinds: Vec<TensorType>,
    mib: usize,
    runs: usize,
    passes: usize,
}

struct Stats {
    mean: Duration,
    min: Duration,
    max: Duration,
    gbps: f64,
    ns_per_block: f64,
    checksum: f64,
}

pub fn parse<I: Iterator<Item = String>>(args: I) -> Result<Options, String> {
    let mut options = Options {
        kinds: KINDS.iter().map(|(_, kind)| *kind).collect(),
        mib: DEFAULT_MIB,
        runs: DEFAULT_RUNS,
        passes: DEFAULT_PASSES,
    };
    let mut selected = Vec::new();
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--kind" => {
                let value = args.next().ok_or_else(|| "--kind needs a value".to_string())?;
                if value == "all" {
                    selected = KINDS.iter().map(|(_, kind)| *kind).collect();
                } else {
                    let kind = KINDS
                        .iter()
                        .find(|(name, _)| *name == value)
                        .map(|(_, kind)| *kind)
                        .ok_or_else(|| format!("unknown kind {value}; use q4_0, q5_0, q8_0, q4_k, q6_k or all"))?;
                    selected.push(kind);
                }
            }
            "--mib" => {
                let value = next_value(&mut args, "--mib")?;
                options.mib = value
                    .parse()
                    .map_err(|_| format!("--mib needs a positive number, got {value}"))?;
                if options.mib == 0 {
                    return Err("--mib must be positive".to_string());
                }
            }
            "--runs" => {
                let value = next_value(&mut args, "--runs")?;
                options.runs = value
                    .parse()
                    .map_err(|_| format!("--runs needs a positive number, got {value}"))?;
                if options.runs == 0 {
                    return Err("--runs must be positive".to_string());
                }
            }
            "--passes" => {
                let value = next_value(&mut args, "--passes")?;
                options.passes = value
                    .parse()
                    .map_err(|_| format!("--passes needs a positive number, got {value}"))?;
                if options.passes == 0 {
                    return Err("--passes must be positive".to_string());
                }
            }
            other => return Err(format!("unknown microbench option {other}")),
        }
    }
    if !selected.is_empty() {
        options.kinds = selected;
    }
    Ok(options)
}

pub fn run(options: &Options) -> ExitCode {
    if backend() != "avx2" {
        eprintln!(
            "microbench requires the avx2 backend, current backend is {}",
            backend()
        );
        return ExitCode::from(2);
    }
    let bytes = options.mib * 1024 * 1024;
    println!("backend\t{}", backend());
    println!("buffer_bytes\t{}", bytes);
    println!("row_elements\t{}", ROW_ELEMENTS);
    println!("runs\t{}", options.runs);
    println!("passes\t{}", options.passes);
    println!("warmup\t{}", WARMUP);
    println!(
        "kind\tmode\tmean_ms\tmin_ms\tmax_ms\tgbps\tns_per_block\tblocks_per_pass\tspeedup_vs_float\tchecksum"
    );
    for kind in &options.kinds {
        let (row_bytes, blocks_per_row) = row_geometry(*kind);
        let rows = bytes / row_bytes;
        let actual_bytes = rows * row_bytes;
        let blocks_per_pass = rows * blocks_per_row;
        let weights = build_weights(*kind, actual_bytes);
        let input = make_input();
        set_int8_kinds(&[]);
        let float = match measure(*kind, &weights, row_bytes, &input, rows, options) {
            Ok(stats) => stats,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::from(2);
            }
        };
        set_int8_kinds(&[*kind]);
        let int8 = match measure(*kind, &weights, row_bytes, &input, rows, options) {
            Ok(stats) => stats,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::from(2);
            }
        };
        print_stats(*kind, "float", &float, blocks_per_pass, 1.0);
        let speedup = float.mean.as_secs_f64() / int8.mean.as_secs_f64();
        print_stats(*kind, "int8", &int8, blocks_per_pass, speedup);
    }
    ExitCode::SUCCESS
}

fn next_value<I: Iterator<Item = String>>(args: &mut I, flag: &str) -> Result<String, String> {
    args.next().ok_or_else(|| format!("{flag} needs a value"))
}

fn row_geometry(kind: TensorType) -> (usize, usize) {
    let layout = kind.layout();
    let block_bytes = layout.bytes as usize;
    let block_elements = layout.elements as usize;
    let blocks_per_row = ROW_ELEMENTS / block_elements;
    (block_bytes * blocks_per_row, blocks_per_row)
}

fn build_weights(kind: TensorType, bytes: usize) -> Vec<u8> {
    let layout = kind.layout();
    let block = layout.bytes as usize;
    let blocks = bytes / block;
    let mut src = vec![0u8; blocks * block];
    let mut state = 0x1234_5678u32;
    for chunk in src.chunks_exact_mut(block) {
        for byte in chunk.iter_mut() {
            *byte = next_byte(&mut state);
        }
        match kind {
            TensorType::Q4_0 => put_scale(chunk, 0, 0x3800),
            TensorType::Q5_0 => put_scale(chunk, 0, 0x3A00),
            TensorType::Q8_0 => put_scale(chunk, 0, 0x3C00),
            TensorType::Q4K => {
                put_scale(chunk, 0, 0x3C00);
                put_scale(chunk, 2, 0x3800);
            }
            TensorType::Q6K => put_scale(chunk, 208, 0x3C00),
            other => unreachable!("unsupported microbench kind {}", other.name()),
        }
    }
    src
}

fn next_byte(state: &mut u32) -> u8 {
    *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*state >> 16) as u8
}

fn put_scale(block: &mut [u8], offset: usize, bits: u16) {
    block[offset..offset + 2].copy_from_slice(&bits.to_le_bytes());
}

fn make_input() -> Vec<f32> {
    (0..ROW_ELEMENTS)
        .map(|index| ((index % 37) as f32 - 18.0) * 0.05)
        .collect()
}

fn measure(
    kind: TensorType,
    weights: &[u8],
    row_bytes: usize,
    input: &[f32],
    rows: usize,
    options: &Options,
) -> Result<Stats, String> {
    let mut out = vec![0f32; rows];
    let mut checksum = 0.0f64;
    for _ in 0..WARMUP {
        dot_rows(kind, weights, row_bytes, input, &mut out)
            .map_err(|error| error.to_string())?;
        checksum += out[0] as f64;
    }
    let mut samples = Vec::with_capacity(options.runs);
    for _ in 0..options.runs {
        let start = Instant::now();
        for _ in 0..options.passes {
            dot_rows(kind, weights, row_bytes, input, &mut out)
                .map_err(|error| error.to_string())?;
            checksum += out[0] as f64;
        }
        samples.push(start.elapsed());
    }
    black_box(checksum);
    let mean = samples.iter().sum::<Duration>() / options.runs as u32;
    let min = *samples.iter().min().expect("runs");
    let max = *samples.iter().max().expect("runs");
    let total_bytes = weights.len() as f64 * options.passes as f64;
    let mean_seconds = mean.as_secs_f64();
    let total_blocks = weights.len() as f64 / kind.layout().bytes as f64 * options.passes as f64;
    Ok(Stats {
        mean,
        min,
        max,
        gbps: total_bytes / mean_seconds / 1e9,
        ns_per_block: mean_seconds * 1e9 / total_blocks,
        checksum,
    })
}

fn print_stats(
    kind: TensorType,
    mode: &str,
    stats: &Stats,
    blocks_per_pass: usize,
    speedup: f64,
) {
    println!(
        "{}\t{}\t{:.3}\t{:.3}\t{:.3}\t{:.2}\t{:.2}\t{}\t{:.3}\t{:.6}",
        kind.name(),
        mode,
        stats.mean.as_secs_f64() * 1e3,
        stats.min.as_secs_f64() * 1e3,
        stats.max.as_secs_f64() * 1e3,
        stats.gbps,
        stats.ns_per_block,
        blocks_per_pass,
        speedup,
        stats.checksum
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_select_every_kind() {
        let options = parse(std::iter::empty()).expect("options");
        assert_eq!(options.kinds.len(), KINDS.len());
        assert_eq!(options.mib, DEFAULT_MIB);
        assert_eq!(options.runs, DEFAULT_RUNS);
        assert_eq!(options.passes, DEFAULT_PASSES);
    }

    #[test]
    fn parses_selected_kind_and_sizes() {
        let options = parse(
            ["--kind", "q4_k", "--mib", "2", "--runs", "2", "--passes", "2"]
                .into_iter()
                .map(String::from),
        )
        .expect("options");
        assert_eq!(options.kinds, vec![TensorType::Q4K]);
        assert_eq!(options.mib, 2);
        assert_eq!(options.runs, 2);
        assert_eq!(options.passes, 2);
    }

    #[test]
    fn rejects_unknown_kind_and_zero_sizes() {
        for args in [
            vec!["--kind", "q2_k"],
            vec!["--mib", "0"],
            vec!["--runs", "0"],
            vec!["--passes", "0"],
            vec!["--other"],
        ] {
            assert!(
                parse(args.iter().cloned().map(String::from)).is_err(),
                "{args:?}"
            );
        }
    }

    #[test]
    fn geometry_is_consistent_for_every_kind() {
        for (_, kind) in KINDS {
            let layout = kind.layout();
            let (row_bytes, blocks) = row_geometry(kind);
            assert!(row_bytes > 0);
            assert_eq!(blocks * layout.bytes as usize, row_bytes);
            assert_eq!(ROW_ELEMENTS % layout.elements as usize, 0);
            assert_eq!(row_bytes / layout.bytes as usize, blocks);
        }
    }

    #[test]
    fn weight_buffers_are_whole_blocks_and_finite() {
        for (_, kind) in KINDS {
            let layout = kind.layout();
            let bytes = layout.bytes as usize * 7;
            let weights = build_weights(kind, bytes);
            assert_eq!(weights.len(), bytes);
            assert!(weights.iter().any(|byte| *byte != 0));
        }
    }
}
