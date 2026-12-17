use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use mindlm_core::crc32::Crc32;
use mindlm_core::gguf::{Gguf, GgufError, TensorType};
use mindlm_core::source::{SourceError, TensorSource};

use crate::format::format_size_into;
use crate::i18n::{text, Lang, Msg};

const SCAN_CHUNK: usize = 256 * 1024;

pub struct Summary {
    pub version: u32,
    pub alignment: u64,
    pub metadata: usize,
    pub tensors: usize,
    pub types: Vec<(TensorType, usize)>,
    pub file_len: u64,
    pub data_offset: u64,
    pub data_len: u64,
}

pub struct Scan {
    pub bytes: u64,
    pub elapsed_ms: u64,
    pub crc32: u32,
}

pub fn summarize(source: impl TensorSource) -> Result<Summary, GgufError> {
    let file_len = source.len();
    let gguf = Gguf::open(source)?;
    let mut types: Vec<(TensorType, usize)> = Vec::new();
    for tensor in gguf.tensors() {
        match types.iter_mut().find(|(kind, _)| *kind == tensor.kind) {
            Some((_, count)) => *count += 1,
            None => types.push((tensor.kind, 1)),
        }
    }
    types.sort_by_key(|(kind, _)| kind.name());
    Ok(Summary {
        version: gguf.version(),
        alignment: gguf.alignment(),
        metadata: gguf.metadata().len(),
        tensors: gguf.tensors().len(),
        types,
        file_len,
        data_offset: gguf.data_offset(),
        data_len: gguf.data_len(),
    })
}

pub fn scan_source<S: TensorSource>(
    source: &S,
    clock: impl Fn() -> u64,
    mut progress: Option<&mut dyn FnMut(u64, u64)>,
) -> Result<Scan, SourceError> {
    let mut buffer = alloc::vec![0u8; SCAN_CHUNK];
    let mut crc = Crc32::new();
    let total = source.len();
    let started = clock();
    let mut offset = 0u64;
    if let Some(callback) = progress.as_mut() {
        callback(offset, total);
    }
    while offset < total {
        let take = (total - offset).min(SCAN_CHUNK as u64) as usize;
        source.read_at(offset, &mut buffer[..take])?;
        crc.update(&buffer[..take]);
        offset += take as u64;
        if let Some(callback) = progress.as_mut() {
            callback(offset, total);
        }
    }
    Ok(Scan {
        bytes: offset,
        elapsed_ms: clock().saturating_sub(started),
        crc32: crc.finish(),
    })
}

pub fn summary_lines(lang: Lang, summary: &Summary) -> Vec<String> {
    let mut lines = Vec::with_capacity(5);
    lines.push(format!(
        "{}: {}, {}: {}",
        text(Msg::GgufVersion, lang),
        summary.version,
        text(Msg::GgufAlignment, lang),
        summary.alignment
    ));
    lines.push(format!(
        "{}: {}, {}: {}",
        text(Msg::GgufMetadata, lang),
        summary.metadata,
        text(Msg::GgufTensors, lang),
        summary.tensors
    ));
    lines.push(format!(
        "{}: {} B, {}",
        text(Msg::GgufData, lang),
        summary.data_offset,
        size_text(summary.data_len)
    ));
    lines.push(format!(
        "{}: {}",
        text(Msg::GgufTypes, lang),
        type_text(summary)
    ));
    lines.push(format!(
        "{}: {}, {}",
        text(Msg::GgufFile, lang),
        size_text(summary.file_len),
        text(Msg::GgufExtentsOk, lang)
    ));
    lines
}

pub fn scan_lines(lang: Lang, scan: &Scan) -> Vec<String> {
    let tenths = scan.bytes.saturating_mul(10_000) / scan.elapsed_ms.max(1) / (1024 * 1024);
    alloc::vec![
        format!(
            "{}: {}",
            text(Msg::GgufScanBytes, lang),
            size_text(scan.bytes)
        ),
        format!(
            "{}: {}.{} MB/s",
            text(Msg::GgufScanSpeed, lang),
            tenths / 10,
            tenths % 10
        ),
        format!("{}: {:08x}", text(Msg::GgufCrc, lang), scan.crc32),
    ]
}

fn type_text(summary: &Summary) -> String {
    let mut text = String::new();
    for (index, (kind, count)) in summary.types.iter().enumerate() {
        if index > 0 {
            text.push_str(", ");
        }
        text.push_str(kind.name());
        text.push(' ');
        text.push_str(&format!("{count}"));
    }
    text
}

fn size_text(bytes: u64) -> String {
    let mut buffer = [0u8; 32];
    String::from(format_size_into(bytes, &mut buffer))
}

#[cfg(test)]
mod tests {
    use super::{scan_lines, scan_source, summary_lines, summarize, Scan};
    use crate::i18n::Lang;

    fn minimal_gguf() -> alloc::vec::Vec<u8> {
        let mut data = alloc::vec::Vec::new();
        data.extend_from_slice(b"GGUF");
        data.extend_from_slice(&3u32.to_le_bytes());
        data.extend_from_slice(&0u64.to_le_bytes());
        data.extend_from_slice(&0u64.to_le_bytes());
        data.resize(64, 0);
        data
    }

    #[test]
    fn summary_reports_an_empty_model() {
        let summary = summarize(minimal_gguf()).expect("valid header");
        assert_eq!(summary.version, 3);
        assert_eq!(summary.metadata, 0);
        assert_eq!(summary.tensors, 0);
        assert_eq!(summary.file_len, 64);
        let lines = summary_lines(Lang::En, &summary);
        assert_eq!(lines.len(), 5);
        assert!(lines[0].contains("3"));
        assert!(lines[4].starts_with("file:"));
    }

    #[test]
    fn scan_covers_the_whole_source_once() {
        let data = minimal_gguf();
        let mut seen = alloc::vec::Vec::new();
        let mut track = |done: u64, total: u64| {
            assert!(done <= total);
            seen.push(done);
        };
        let ticks = core::cell::Cell::new(0u64);
        let scan = scan_source(
            &data,
            || {
                ticks.set(ticks.get() + 1);
                ticks.get()
            },
            Some(&mut track),
        )
        .expect("scan");
        assert_eq!(scan.bytes, data.len() as u64);
        assert_eq!(seen.last().copied(), Some(data.len() as u64));
        assert!(scan.elapsed_ms >= 1);
    }

    #[test]
    fn scan_without_progress_matches_the_data_crc() {
        let data = minimal_gguf();
        let scan = scan_source(&data, || 0, None).expect("scan");
        let mut crc = mindlm_core::crc32::Crc32::new();
        crc.update(&data);
        assert_eq!(scan.crc32, crc.finish());
        assert_eq!(scan.bytes, data.len() as u64);
    }

    #[test]
    fn scan_lines_use_the_requested_language() {
        let scan = Scan {
            bytes: 1024,
            elapsed_ms: 1,
            crc32: 0x1234_5678,
        };
        let en = scan_lines(Lang::En, &scan);
        let uk = scan_lines(Lang::Uk, &scan);
        assert_eq!(en.len(), 3);
        assert!(en[2].ends_with("12345678"));
        assert_ne!(en[0], uk[0]);
        assert!(en[2].contains("crc32"));
    }

    #[test]
    fn summarize_rejects_a_bad_magic() {
        let error = summarize(&b"XXXX"[..]).err().expect("error");
        assert_eq!(
            alloc::string::ToString::to_string(&error),
            "file is not a GGUF model"
        );
    }
}
