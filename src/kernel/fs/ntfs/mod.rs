mod attr;
mod boot;
mod file;
mod index;
mod mft;
mod record;
mod runlist;

use core::cell::RefCell;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::detect::FsKind;
use crate::kernel::fs::entry::{FsEntry, NodeId};
use crate::kernel::fs::unicode::{string_to_utf16, utf16_to_string, utf16le_bytes_to_string};
use crate::kernel::fs::volume::{FileReader, FileSystem};
use crate::kernel::fs::FsError;
use crate::kernel::utils::bootlog;
use boot::Boot;
use mft::Mft;
use record::FileRecord;

const ROOT_RECORD: u64 = 5;
const VOLUME_RECORD: u64 = 3;
const UPCASE_RECORD: u64 = 10;
const UPCASE_BYTES: u64 = 128 * 1024;
const MAX_INDEX_BLOCKS: u64 = 4096;
const MAX_INDEX_ENTRIES: usize = 2048;
const MAX_ATTRIBUTE_LIST_BYTES: u64 = 128 * 1024;
const MAX_DATA_SEGMENTS: usize = 512;
const MAX_DATA_EXTENSIONS: usize = 256;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x1000_0000;
const NAMESPACE_DOS: u8 = 2;
const NODE_RECORD_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

pub struct Ntfs {
    part_start: u32,
    part_total: u32,
    boot: Boot,
    mft: Mft,
    upcase: Vec<u16>,
    cache: RefCell<Option<(u64, FileRecord)>>,
}

pub fn volume_label_at(drive: &dyn BlockDevice, part_start: u32, part_total: u32) -> Option<String> {
    let mut sector = [0u8; 512];
    drive.read_sector(part_start, &mut sector).ok()?;
    let boot = boot::parse(&sector).ok()?;
    let mft = Mft::open(drive, part_start, part_total, &boot).ok()?;
    let mut raw = mft.read_record(drive, part_start, VOLUME_RECORD).ok()?;
    let record = record::parse(&mut raw, boot.bytes_per_sector).ok()?;
    let attr = record
        .attrs
        .iter()
        .find(|attr| attr.kind == record::ATTR_VOLUME_NAME)?;
    let text = utf16le_bytes_to_string(attr.resident.as_ref()?);
    let text = text.trim();
    if text.is_empty() {
        None
    } else {
        Some(String::from(text))
    }
}

impl Ntfs {
    pub fn open_at(
        drive: &dyn BlockDevice,
        part_start: u32,
        part_total: u32,
    ) -> Result<Self, FsError> {
        let mut sector = [0u8; 512];
        drive.read_sector(part_start, &mut sector)?;
        let boot = boot::parse(&sector)?;
        let mft = Mft::open(drive, part_start, part_total, &boot)?;
        let mut fs = Self {
            part_start,
            part_total,
            boot,
            mft,
            upcase: Vec::new(),
            cache: RefCell::new(None),
        };
        fs.upcase = fs.load_upcase(drive).unwrap_or_default();
        bootlog::log(&format!(
            "NTFS: mounted at LBA {}, cluster {}, mft LCN {}, record {}, upcase {}\n",
            part_start,
            boot.cluster_size,
            boot.mft_lcn,
            boot.mft_record_size,
            fs.upcase.len()
        ));
        Ok(fs)
    }

    fn record(&self, drive: &dyn BlockDevice, number: u64) -> Result<FileRecord, FsError> {
        if let Some((cached, record)) = self.cache.borrow().as_ref() {
            if *cached == number {
                return Ok(record.clone());
            }
        }
        let mut raw = self.mft.read_record(drive, self.part_start, number)?;
        let record = record::parse(&mut raw, self.boot.bytes_per_sector)?;
        if !record.is_in_use() {
            return Err(FsError::NotFound);
        }
        *self.cache.borrow_mut() = Some((number, record.clone()));
        Ok(record)
    }

    fn read_attr(
        &self,
        drive: &dyn BlockDevice,
        attr: &record::Attribute,
        limit: u64,
    ) -> Result<Vec<u8>, FsError> {
        if let Some(value) = &attr.resident {
            let len = value.len().min(limit as usize);
            let mut buf = Vec::new();
            buf.try_reserve_exact(len)
                .map_err(|_| FsError::BufferTooSmall)?;
            buf.extend_from_slice(&value[..len]);
            return Ok(buf);
        }
        let Some(non_resident) = &attr.non_resident else {
            return Err(FsError::Corrupt);
        };
        let size = non_resident.data_size.min(limit);
        let length = usize::try_from(size).map_err(|_| FsError::BufferTooSmall)?;
        let mut buf = Vec::new();
        buf.try_reserve_exact(length)
            .map_err(|_| FsError::BufferTooSmall)?;
        buf.resize(length, 0);
        let got = runlist::read_at(
            drive,
            self.part_start,
            self.part_total,
            self.boot.cluster_size,
            &non_resident.runs,
            0,
            non_resident.data_size,
            &mut buf,
        )?;
        buf.truncate(got);
        Ok(buf)
    }

    fn load_upcase(&self, drive: &dyn BlockDevice) -> Result<Vec<u16>, FsError> {
        let record = self.record(drive, UPCASE_RECORD)?;
        let Some(data) = attr::data(&record) else {
            return Ok(Vec::new());
        };
        let bytes = self.read_attr(drive, data, UPCASE_BYTES)?;
        let mut units = Vec::new();
        units
            .try_reserve_exact(bytes.len() / 2)
            .map_err(|_| FsError::BufferTooSmall)?;
        for pair in bytes.chunks_exact(2) {
            units.push(u16::from_le_bytes([pair[0], pair[1]]));
        }
        Ok(units)
    }

    fn data_attribute(
        &self,
        drive: &dyn BlockDevice,
        record_number: u64,
        record: &FileRecord,
    ) -> Result<Option<record::Attribute>, FsError> {
        let Some(list_attr) = record
            .attrs
            .iter()
            .find(|attr| attr.kind == record::ATTR_ATTRIBUTE_LIST)
        else {
            return Ok(attr::data(record).cloned());
        };
        if let Some(non_resident) = &list_attr.non_resident {
            if non_resident.data_size > MAX_ATTRIBUTE_LIST_BYTES {
                return Err(FsError::BufferTooSmall);
            }
        }
        if let Some(value) = &list_attr.resident {
            if value.len() as u64 > MAX_ATTRIBUTE_LIST_BYTES {
                return Err(FsError::BufferTooSmall);
            }
        }
        let list_bytes = self.read_attr(drive, list_attr, MAX_ATTRIBUTE_LIST_BYTES)?;
        let entries = attr::parse_list(&list_bytes)?;
        let mut segments = Vec::new();
        let mut total_runs = 0usize;
        for attr in &record.attrs {
            if attr.kind == record::ATTR_DATA && attr.name.is_empty() {
                add_segment(&mut segments, &mut total_runs, attr.clone())?;
            }
        }
        let mut visited: Vec<(u64, u64)> = Vec::new();
        visited
            .try_reserve_exact(MAX_DATA_EXTENSIONS)
            .map_err(|_| FsError::BufferTooSmall)?;
        for entry in &entries {
            if entry.kind != record::ATTR_DATA || !entry.name.is_empty() {
                continue;
            }
            if entry.record == record_number {
                continue;
            }
            if visited.contains(&(entry.record, entry.lowest_vcn)) {
                continue;
            }
            if visited.len() >= MAX_DATA_EXTENSIONS {
                return Err(FsError::BufferTooSmall);
            }
            visited.push((entry.record, entry.lowest_vcn));
            let mut raw = self.mft.read_record(drive, self.part_start, entry.record)?;
            let extension = record::parse(&mut raw, self.boot.bytes_per_sector)?;
            if extension.base_ref & NODE_RECORD_MASK != record_number
                || (extension.base_ref >> 48) as u16 != record.sequence
                || !extension.is_in_use()
            {
                return Err(FsError::Corrupt);
            }
            if entry.sequence != 0 && extension.sequence != entry.sequence {
                return Err(FsError::NotFound);
            }
            for attr in extension.attrs {
                if attr.kind == record::ATTR_DATA && attr.name.is_empty() {
                    let lowest = attr
                        .non_resident
                        .as_ref()
                        .map_or(0, |data| data.lowest_vcn);
                    if lowest == entry.lowest_vcn {
                        add_segment(&mut segments, &mut total_runs, attr)?;
                    }
                }
            }
        }
        if segments.is_empty() {
            return Ok(None);
        }
        let merged = attr::merge_segments(&segments, self.boot.cluster_size)?;
        let runs = merged
            .non_resident
            .as_ref()
            .map_or(0, |data| data.runs.len());
        bootlog::log(&format!(
            "NTFS: record {} attribute list, {} data segment(s), {} run(s)\n",
            record_number,
            segments.len(),
            runs
        ));
        Ok(Some(merged))
    }

    fn entries(&self, drive: &dyn BlockDevice, dir: u64) -> Result<Vec<index::IndexEntry>, FsError> {
        let record_number = node_record(dir);
        let record = self.record(drive, record_number)?;
        if !record.is_dir() {
            return Err(FsError::DirNotFound);
        }
        let mut out = Vec::new();
        if let Some(root) = attr::index_root(&record) {
            let value = root.resident.as_deref().ok_or(FsError::Corrupt)?;
            out.extend(index::parse_root(value)?);
            if out.len() > MAX_INDEX_ENTRIES {
                return Err(FsError::BufferTooSmall);
            }
        }
        let mut skipped = 0u32;
        if let Some(allocation) = attr::index_allocation(&record) {
            let Some(non_resident) = &allocation.non_resident else {
                return Err(FsError::Corrupt);
            };
            let block_size = self.boot.index_record_size as u64;
            if block_size == 0 {
                return Err(FsError::Corrupt);
            }
            let size = if non_resident.initialized_size == 0 {
                non_resident.data_size
            } else {
                non_resident.data_size.min(non_resident.initialized_size)
            };
            let partition_bytes = self.part_total as u64 * 512;
            if size > partition_bytes {
                return Err(FsError::Corrupt);
            }
            let count = size.div_ceil(block_size);
            if count > MAX_INDEX_BLOCKS {
                return Err(FsError::Corrupt);
            }
            let mut buf = vec![0u8; block_size as usize];
            for index in 0..count {
                let offset = index * block_size;
                let got = runlist::read_at(
                    drive,
                    self.part_start,
                    self.part_total,
                    self.boot.cluster_size,
                    &non_resident.runs,
                    offset,
                    size,
                    &mut buf,
                )?;
                if got < buf.len() || &buf[0..4] != b"INDX" {
                    skipped += 1;
                    continue;
                }
                match index::parse_block(&mut buf, self.boot.bytes_per_sector) {
                    Ok(entries) => {
                        if out.len().saturating_add(entries.len()) > MAX_INDEX_ENTRIES {
                            return Err(FsError::BufferTooSmall);
                        }
                        out.extend(entries);
                    }
                    Err(FsError::Corrupt) => skipped += 1,
                    Err(err) => return Err(err),
                }
            }
        }
        out.retain(|entry| entry.parent == record_number);
        dedupe_entries(&mut out);
        if out.is_empty() && skipped > 0 {
            bootlog::log(&format!(
                "NTFS: dir {} index unreadable, {} block(s) skipped\n",
                record_number, skipped
            ));
            return Err(FsError::Corrupt);
        }
        if skipped > 0 {
            bootlog::log(&format!(
                "NTFS: dir {} index partial, {} block(s) skipped\n",
                record_number, skipped
            ));
        }
        Ok(out)
    }

    fn find(
        &self,
        drive: &dyn BlockDevice,
        dir: u64,
        name: &str,
    ) -> Result<index::IndexEntry, FsError> {
        let query = string_to_utf16(name);
        for entry in self.entries(drive, dir)? {
            if entry.namespace != NAMESPACE_DOS && name_eq(&entry.name, &query, &self.upcase) {
                return Ok(entry);
            }
        }
        Err(FsError::NotFound)
    }
}

fn add_segment(
    segments: &mut Vec<record::Attribute>,
    total_runs: &mut usize,
    segment: record::Attribute,
) -> Result<(), FsError> {
    if segments.len() >= MAX_DATA_SEGMENTS {
        return Err(FsError::BufferTooSmall);
    }
    let runs = segment
        .non_resident
        .as_ref()
        .map_or(0, |data| data.runs.len());
    let next_runs = total_runs
        .checked_add(runs)
        .ok_or(FsError::BufferTooSmall)?;
    if next_runs > attr::MAX_MERGED_RUNS {
        return Err(FsError::BufferTooSmall);
    }
    if segments.try_reserve(1).is_err() {
        return Err(FsError::BufferTooSmall);
    }
    segments.push(segment);
    *total_runs = next_runs;
    Ok(())
}

fn upcase_unit(unit: u16, table: &[u16]) -> u16 {
    match table.get(unit as usize) {
        Some(value) => *value,
        None if unit < 128 => (unit as u8).to_ascii_uppercase() as u16,
        None => unit,
    }
}

fn name_eq(a: &[u16], b: &[u16], table: &[u16]) -> bool {
    a.len() == b.len()
        && a
            .iter()
            .zip(b.iter())
            .all(|(left, right)| upcase_unit(*left, table) == upcase_unit(*right, table))
}

fn node_from(entry: &index::IndexEntry) -> NodeId {
    ((entry.sequence as u64) << 48) | (entry.record & NODE_RECORD_MASK)
}

fn node_record(node: NodeId) -> u64 {
    node & NODE_RECORD_MASK
}

fn node_sequence(node: NodeId) -> u16 {
    (node >> 48) as u16
}

fn dedupe_entries(entries: &mut Vec<index::IndexEntry>) {
    entries.sort_by(|left, right| {
        left.record
            .cmp(&right.record)
            .then_with(|| left.name.cmp(&right.name))
    });
    entries.dedup_by(|left, right| left.record == right.record && left.name == right.name);
}

fn to_entry(entry: &index::IndexEntry) -> FsEntry {
    FsEntry::new(
        utf16_to_string(&entry.name),
        String::new(),
        entry.flags & FILE_ATTRIBUTE_DIRECTORY != 0,
        entry.size,
        node_from(entry),
    )
}

impl FileSystem for Ntfs {
    fn kind(&self) -> FsKind {
        FsKind::Ntfs
    }

    fn root(&self) -> NodeId {
        ROOT_RECORD
    }

    fn lookup(
        &self,
        drive: &dyn BlockDevice,
        dir: NodeId,
        name: &str,
    ) -> Result<FsEntry, FsError> {
        let entry = self.find(drive, dir, name)?;
        Ok(to_entry(&entry))
    }

    fn read_dir(&self, drive: &dyn BlockDevice, dir: NodeId) -> Result<Vec<FsEntry>, FsError> {
        Ok(self
            .entries(drive, dir)?
            .iter()
            .filter(|entry| entry.namespace != NAMESPACE_DOS)
            .map(to_entry)
            .collect())
    }

    fn open(
        &self,
        drive: &dyn BlockDevice,
        entry: &FsEntry,
    ) -> Result<Box<dyn FileReader>, FsError> {
        let record_number = node_record(entry.node);
        let record = self.record(drive, record_number)?;
        let sequence = node_sequence(entry.node);
        if sequence != 0 && record.sequence != sequence {
            return Err(FsError::NotFound);
        }
        if record.base_ref != 0 {
            return Err(FsError::UnsupportedFeature);
        }
        let data = self.data_attribute(drive, record_number, &record)?;
        let reader =
            file::NtfsReader::open(data.as_ref(), self.part_start, self.part_total, &self.boot)?;
        Ok(Box::new(reader))
    }
}
