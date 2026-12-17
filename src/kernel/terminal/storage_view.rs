use alloc::string::String;
use alloc::vec::Vec;
use mindos_common::style::Style;
use crate::kernel::fs::{FsKind, PartitionInfo, PartitionKind};
use crate::kernel::utils::i18n::{tr, Msg};
use crate::kernel::utils::math::{format_size, format_u32};

pub fn drive_line(id: u8, model: &str, size_mb: u32, active: bool) -> (String, Style) {
    let mut line = String::from("  [");
    line.push((b'A' + (id % 26)) as char);
    line.push_str("] ");
    line.push_str(model);
    line.push_str(" (");
    line.push_str(&format_size(size_mb as u64 * 1024 * 1024));
    line.push(')');
    if active {
        line.push_str(tr(Msg::ActiveMark));
    }
    (line, if active { Style::Success } else { Style::Muted })
}

pub fn partition_lines(
    parts: &[PartitionInfo],
    labels: &[Option<String>],
    mounted: Option<u32>,
) -> Vec<(String, Style)> {
    parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            let label = labels.get(index).and_then(|label| label.clone());
            partition_line(part, mounted == Some(part.number), label.as_deref())
        })
        .collect()
}

pub fn partition_line(
    part: &PartitionInfo,
    mounted: bool,
    label: Option<&str>,
) -> (String, Style) {
    let mut line = String::from("      ");
    if part.number == 0 {
        line.push_str(tr(Msg::PartWholeDisk));
    } else {
        line.push('#');
        let mut num_buf = [0u8; 10];
        line.push_str(format_u32(part.number, &mut num_buf));
    }
    line.push_str("  ");
    line.push_str(kind_label(part.kind));
    line.push_str("  ");
    line.push_str(&format_size(part.size_mb() as u64 * 1024 * 1024));
    line.push_str("  ");
    line.push_str(fs_label(part.fs));
    if let Some(name) = label {
        line.push_str("  \"");
        line.push_str(name);
        line.push('"');
    }
    if mounted {
        line.push_str(tr(Msg::MountedShortMark));
    }
    let style = if mounted {
        Style::Success
    } else {
        match part.fs {
            FsKind::BitLocker => Style::Accent,
            FsKind::Unknown => Style::Hint,
            _ => Style::Muted,
        }
    };
    (line, style)
}

pub fn no_table_line() -> (String, Style) {
    let mut line = String::from("      ");
    line.push_str(tr(Msg::NoPartTable));
    (line, Style::Hint)
}

pub fn stalled_line() -> (String, Style) {
    let mut line = String::from("      ");
    line.push_str(tr(Msg::PartNotResponding));
    (line, Style::Hint)
}

pub fn retry_line() -> (String, Style) {
    let mut line = String::from("      ");
    line.push_str(tr(Msg::RetryDriveHint));
    (line, Style::Hint)
}

pub fn kind_label(kind: PartitionKind) -> &'static str {
    match kind {
        PartitionKind::Esp => tr(Msg::PartEsp),
        PartitionKind::BasicData | PartitionKind::Fat => tr(Msg::PartBasic),
        PartitionKind::Recovery => tr(Msg::PartRecovery),
        PartitionKind::Msr => tr(Msg::PartMsr),
        PartitionKind::Other => tr(Msg::PartOther),
    }
}

pub fn fs_label(fs: FsKind) -> &'static str {
    match fs {
        FsKind::Fat => "FAT",
        FsKind::Ntfs => "NTFS",
        FsKind::ExFat => "exFAT",
        FsKind::BitLocker => tr(Msg::PartBitLocker),
        FsKind::Unknown => tr(Msg::PartUnknownFs),
    }
}
