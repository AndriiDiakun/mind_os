use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use mindos_common::report::Writer;
use mindos_common::style::Style;
use crate::kernel::fs::{err_text, FsContext, FsError, VfsManager};
use crate::kernel::memory::{class_bytes, heap_stats, FRAME_ALLOCATOR, HEAP_CLASSES};
use crate::kernel::terminal::storage_view;
use crate::kernel::user::abi::{INFO_CPU, INFO_DRIVES, INFO_MEM};
use crate::kernel::utils::i18n::{plural, tr, Msg};
use crate::kernel::utils::math::{format_size, format_u32};
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::bootlog;

static USABLE_MEMORY_BYTES: AtomicU64 = AtomicU64::new(0);
static TOTAL_MEMORY_BYTES: AtomicU64 = AtomicU64::new(0);
static CPU_BRAND: SpinMutex<String> = SpinMutex::new(String::new());

pub fn set_memory(usable: u64, total: u64) {
    USABLE_MEMORY_BYTES.store(usable, Ordering::Release);
    TOTAL_MEMORY_BYTES.store(total, Ordering::Release);
}

pub fn set_cpu_brand(brand: &str) {
    *CPU_BRAND.lock() = String::from(brand);
}

pub fn memory_bytes() -> (u64, u64) {
    (
        USABLE_MEMORY_BYTES.load(Ordering::Acquire),
        TOTAL_MEMORY_BYTES.load(Ordering::Acquire),
    )
}

pub fn ram_usage() -> (u64, u64) {
    let stats = FRAME_ALLOCATOR.lock().stats();
    (
        stats.allocated as u64 * 4096,
        stats.total as u64 * 4096,
    )
}

pub fn memory_events() -> u64 {
    crate::kernel::memory::memory_events()
}

fn encode(lines: Vec<(String, Style)>, out: &mut [u8]) -> Option<usize> {
    let mut writer = Writer::new(out);
    for (text, style) in lines {
        if !writer.push(style, &text) {
            return None;
        }
    }
    Some(writer.len())
}

pub fn info_report(
    op: u64,
    vfs: &VfsManager,
    context: &FsContext,
    out: &mut [u8],
) -> Option<usize> {
    let lines = match op {
        INFO_DRIVES => drives_in(vfs, context),
        INFO_MEM => {
            let (usable, total) = memory_bytes();
            memory(usable, total)
        }
        INFO_CPU => vec![cpu_line(&CPU_BRAND.lock())],
        _ => return None,
    };
    encode(lines, out)
}

pub fn drive_report_in(
    vfs: &VfsManager,
    context: &FsContext,
    id: u8,
    number: Option<u32>,
    next: &mut Option<FsContext>,
    out: &mut [u8],
) -> Option<usize> {
    let (lines, switched) = drive_at(vfs, context, id, number);
    *next = switched;
    encode(lines, out)
}

pub fn drives(vfs: &VfsManager) -> Vec<(String, Style)> {
    let context = vfs.current_context();
    drives_in(vfs, &context)
}

pub fn drives_in(vfs: &VfsManager, context: &FsContext) -> Vec<(String, Style)> {
    bootlog::log("INFO: drives request\n");
    let drives = vfs.drive_info(context);
    bootlog::log(&format!("INFO: drives built {} drive(s)\n", drives.len()));
    if drives.is_empty() {
        return vec![(String::from(tr(Msg::NoDrivesDetected)), Style::Error)];
    }

    let mut list = Vec::new();
    list.push((String::from(tr(Msg::StorageTitle)), Style::Title));
    for drive in drives {
        list.push(storage_view::drive_line(
            drive.id,
            &drive.model,
            drive.size_mb,
            drive.active,
        ));
        if drive.parts.is_empty() && !drive.stalled {
            list.push(storage_view::no_table_line());
            continue;
        }
        list.extend(storage_view::partition_lines(
            &drive.parts,
            &drive.labels,
            drive.mounted,
        ));
        if drive.stalled {
            list.push(storage_view::stalled_line());
            list.push(storage_view::retry_line());
        }
    }
    list
}

pub fn memory(usable_bytes: u64, total_bytes: u64) -> Vec<(String, Style)> {
    let usable_mb = (usable_bytes / (1024 * 1024)) as u32;
    let total_mb = (total_bytes / (1024 * 1024)) as u32;
    let snapshot = heap_stats();

    let mut u_buf = [0u8; 10];
    let mut t_buf = [0u8; 10];
    let mut ha_buf = [0u8; 10];
    let mut ht_buf = [0u8; 10];
    let mut wf_buf = [0u8; 10];
    let mut wn_buf = [0u8; 10];

    let mut phys = String::from(tr(Msg::MemPhysicalPrefix));
    phys.push_str(format_u32(usable_mb, &mut u_buf));
    phys.push_str(tr(Msg::MemFreeOf));
    phys.push_str(format_u32(total_mb, &mut t_buf));
    phys.push_str(tr(Msg::MemTotalSuffix));

    let mut heap = String::from(tr(Msg::MemKernelPrefix));
    heap.push_str(format_u32((snapshot.live_bytes / 1024) as u32, &mut ha_buf));
    heap.push_str(tr(Msg::MemInUseOf));
    heap.push_str(format_u32((snapshot.total_bytes / 1024) as u32, &mut ht_buf));
    heap.push_str(tr(Msg::MemKernelTotalSuffix));

    let mut walk = String::from(tr(Msg::MemHeapWalkPrefix));
    walk.push_str(format_u32((snapshot.walk_free / 1024) as u32, &mut wf_buf));
    walk.push_str(tr(Msg::MemFreeSuffix));
    walk.push_str(format_u32(snapshot.walk_nodes as u32, &mut wn_buf));
    walk.push_str(plural(
        snapshot.walk_nodes as u32,
        Msg::MemNodeOne,
        Msg::MemNodeFew,
        Msg::MemNodeMany,
    ));
    if !snapshot.walk_ok {
        walk.push_str(tr(Msg::MemCycle));
    }
    if snapshot.corrupt {
        walk.push_str(tr(Msg::MemCorrupt));
    }

    let mut list = vec![(phys, Style::Success), (heap, Style::Dir), (walk, Style::Muted)];
    let mut cb_buf = [0u8; 10];
    let mut ck_buf = [0u8; 10];
    for index in 0..HEAP_CLASSES {
        let blocks = snapshot.live_blocks[index];
        if blocks == 0 {
            continue;
        }
        let mut line = String::from(tr(Msg::MemUpToPrefix));
        line.push_str(format_u32(class_bytes(index) as u32, &mut cb_buf));
        line.push_str(tr(Msg::MemBytesSuffix));
        line.push_str(format_u32(blocks, &mut ck_buf));
        line.push_str(plural(
            blocks,
            Msg::MemBlockOne,
            Msg::MemBlockFew,
            Msg::MemBlockMany,
        ));
        line.push_str(format_u32(
            (snapshot.live_class_bytes[index] / 1024) as u32,
            &mut cb_buf,
        ));
        line.push_str(tr(Msg::MemKiBSuffix));
        list.push((line, Style::Hint));
    }
    list
}

pub fn cpu_line(brand: &str) -> (String, Style) {
    let mut line = String::from(tr(Msg::CpuPrefix));
    line.push_str(brand);
    (line, Style::Success)
}

pub fn drive(vfs: &VfsManager, id: u8, number: Option<u32>) -> Vec<(String, Style)> {
    let context = vfs.current_context();
    let (lines, next) = drive_at(vfs, &context, id, number);
    if let Some(next) = next {
        vfs.set_current_context(next);
    }
    lines
}

fn drive_at(
    vfs: &VfsManager,
    context: &FsContext,
    id: u8,
    number: Option<u32>,
) -> (Vec<(String, Style)>, Option<FsContext>) {
    let switched = match number {
        Some(number) => vfs.mount_partition_in(context, id, number),
        None => vfs.switch_drive_in(context, id),
    };
    match switched {
        Ok(next) => {
            let mut msg = String::from(tr(Msg::SwitchedPrefix));
            msg.push((b'A' + (id % 26)) as char);
            if let Some(part) = vfs.partition_of(&next) {
                msg.push_str(tr(Msg::PartitionWord));
                let mut num_buf = [0u8; 10];
                msg.push_str(format_u32(part.number, &mut num_buf));
                msg.push_str(" (");
                msg.push_str(storage_view::fs_label(part.fs));
                msg.push_str(", ");
                msg.push_str(&format_size(part.size_mb() as u64 * 1024 * 1024));
                msg.push(')');
            }
            msg.push('.');
            (vec![(msg, Style::Success)], Some(next))
        }
        Err(err) => (drive_error(vfs, context, id, number, err), None),
    }
}

fn drive_error(
    vfs: &VfsManager,
    context: &FsContext,
    id: u8,
    number: Option<u32>,
    err: FsError,
) -> Vec<(String, Style)> {
    let message = match err {
        FsError::Encrypted => tr(Msg::ErrEncrypted),
        FsError::PartitionNotFound => tr(Msg::PartitionNotFound),
        FsError::Timeout => tr(Msg::PartNotResponding),
        FsError::UnsupportedFs if number.is_some() => tr(Msg::UnreadablePartition),
        FsError::UnsupportedFs => tr(Msg::NoDataPartition),
        _ => return vec![(String::from(err_text(err)), Style::Error)],
    };
    let Some(drive) = vfs
        .drive_info(context)
        .into_iter()
        .find(|drive| drive.id == id)
    else {
        return vec![(String::from(err_text(err)), Style::Error)];
    };
    let mut list = Vec::new();
    let mut header = String::from(message);
    if err == FsError::PartitionNotFound {
        header.push((b'A' + (id % 26)) as char);
    }
    list.push((header, Style::Error));
    if drive.parts.is_empty() {
        if drive.stalled {
            list.push(storage_view::stalled_line());
        } else {
            list.push(storage_view::no_table_line());
        }
        return list;
    }
    list.extend(storage_view::partition_lines(
        &drive.parts,
        &drive.labels,
        None,
    ));
    if drive.stalled {
        list.push(storage_view::stalled_line());
    }
    if number.is_none() && err != FsError::Timeout {
        let mut hint = String::from(tr(Msg::ChoosePartitionHint));
        hint.push((b'A' + (id % 26)) as char);
        hint.push_str(" <");
        hint.push_str(tr(Msg::PartitionNumber));
        hint.push('>');
        list.push((hint, Style::Dir));
    }
    list
}
