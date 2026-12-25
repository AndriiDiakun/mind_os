use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use mindlm_core::source::TensorSource;

use crate::file_source::FileSource;
use mindlm_core::crc32::Crc32;

const CHUNK_BYTES: usize = 1 << 20;

pub fn run(path: &Path) -> ExitCode {
    let source = match FileSource::open(path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("cannot open {}: {error}", path.display());
            return ExitCode::from(1);
        }
    };
    let length = source.len();
    let mut buffer = vec![0u8; CHUNK_BYTES];
    let mut crc = Crc32::new();
    let started = Instant::now();
    let mut offset = 0u64;
    let mut step = 0u64;

    while offset < length {
        let count = ((length - offset) as usize).min(CHUNK_BYTES);
        if let Err(error) = source.read_at(offset, &mut buffer[..count]) {
            eprintln!();
            eprintln!("read failed at offset {offset}: {error:?}");
            return ExitCode::from(1);
        }
        crc.update(&buffer[..count]);
        offset += count as u64;
        let percent = offset * 100 / length.max(1);
        while step < percent / 10 {
            step += 1;
            eprint!("\rscan {:>3}%", step * 10);
            let _ = std::io::stderr().flush();
        }
    }

    let elapsed = started.elapsed();
    let seconds = elapsed.as_secs_f64().max(1e-9);
    eprintln!();
    println!("file      : {}", path.display());
    println!("bytes     : {length}");
    println!("crc32     : {:08x}", crc.finish());
    println!("elapsed   : {:.3} s", seconds);
    println!(
        "throughput: {:.1} MiB/s",
        length as f64 / seconds / (1024.0 * 1024.0)
    );
    ExitCode::SUCCESS
}
