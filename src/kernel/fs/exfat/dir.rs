use alloc::string::String;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::unicode::{string_to_utf16, utf16_to_string};
use crate::kernel::fs::FsError;
use super::entry::{self, ATTR_DIRECTORY, ENTRY_END, ENTRY_FILE, ENTRY_NAME, ENTRY_STREAM, ENTRY_VOLUME_LABEL, FLAG_ALLOCATION, FLAG_NO_FAT_CHAIN};
use super::stream::{Cursor, Stream};
use super::upcase::UpCase;
use super::Layout;

const MAX_ENTRIES: u64 = 4096;
const MAX_DIR_BYTES: usize = 256 * 1024;
const MAX_SECONDARY: usize = 18;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryPos {
    pub lba: u32,
    pub index: u8,
}

impl EntryPos {
    pub fn key(self) -> u64 {
        ((self.lba as u64) << 8) | self.index as u64
    }
}

#[derive(Clone, Debug)]
pub struct EntrySet {
    pub pos: EntryPos,
    pub slots: Vec<EntryPos>,
    pub raw: Vec<[u8; 32]>,
    pub attributes: u16,
    pub first_cluster: u32,
    pub data_len: u64,
    pub valid_len: u64,
    pub no_fat_chain: bool,
    pub name: Vec<u16>,
}

impl EntrySet {
    pub fn is_dir(&self) -> bool {
        self.attributes & ATTR_DIRECTORY != 0
    }

    pub fn stream(&self) -> Stream {
        Stream {
            first_cluster: self.first_cluster,
            data_len: self.data_len,
            valid_len: self.valid_len,
            no_fat_chain: self.no_fat_chain,
        }
    }
}

struct DirWalker {
    cursor: Cursor,
    layout: Layout,
    data_len: u64,
    sector: u32,
    index: u8,
    lba: u32,
    buf: [u8; 512],
    valid: bool,
    offset: u64,
}

impl DirWalker {
    fn new(stream: Stream, layout: Layout) -> Self {
        let cursor = Cursor::new(stream);
        let lba = if cursor.done() {
            0
        } else {
            layout.cluster_lba(cursor.cluster())
        };
        Self {
            cursor,
            layout,
            data_len: stream.data_len,
            sector: 0,
            index: 0,
            lba,
            buf: [0u8; 512],
            valid: false,
            offset: 0,
        }
    }

    fn next_entry(&mut self, drive: &dyn BlockDevice) -> Result<Option<(EntryPos, [u8; 32])>, FsError> {
        if self.cursor.done() {
            return Ok(None);
        }
        if self.data_len != u64::MAX
            && self.offset.checked_add(32).map_or(true, |end| end > self.data_len)
        {
            return Ok(None);
        }
        if !self.valid {
            drive.read_sector(self.lba, &mut self.buf)?;
            self.valid = true;
        }
        let pos = EntryPos {
            lba: self.lba,
            index: self.index,
        };
        let start = self.index as usize * 32;
        let mut entry = [0u8; 32];
        entry.copy_from_slice(&self.buf[start..start + 32]);
        self.offset += 32;
        self.index += 1;
        if self.index == 16 {
            self.index = 0;
            self.valid = false;
            self.sector += 1;
            if self.sector >= self.layout.sectors_per_cluster {
                self.sector = 0;
                self.cursor.advance(drive, &self.layout)?;
                if !self.cursor.done() {
                    self.lba = self.layout.cluster_lba(self.cursor.cluster());
                }
            } else {
                self.lba += 1;
            }
        }
        Ok(Some((pos, entry)))
    }
}

pub fn walk_sets<F>(
    drive: &dyn BlockDevice,
    layout: &Layout,
    stream: Stream,
    mut visit: F,
) -> Result<(), FsError>
where
    F: FnMut(&EntrySet) -> Result<bool, FsError>,
{
    let mut walker = DirWalker::new(stream, *layout);
    let mut seen = 0u64;
    let mut bytes = 0usize;
    while let Some((pos, entry)) = walker.next_entry(drive)? {
        seen += 1;
        if seen > MAX_ENTRIES {
            break;
        }
        if entry[0] == ENTRY_END {
            break;
        }
        if entry[0] == ENTRY_FILE {
            if let Some(set) = read_set(drive, layout, &mut walker, pos, &entry)? {
                let used = set
                    .raw
                    .len()
                    .saturating_mul(32)
                    .saturating_add(set.name.len().saturating_mul(2))
                    .saturating_add(64);
                bytes = bytes.saturating_add(used);
                if bytes > MAX_DIR_BYTES {
                    return Err(FsError::BufferTooSmall);
                }
                if !visit(&set)? {
                    break;
                }
            }
        }
    }
    Ok(())
}

fn read_set(
    drive: &dyn BlockDevice,
    layout: &Layout,
    walker: &mut DirWalker,
    pos: EntryPos,
    primary: &[u8; 32],
) -> Result<Option<EntrySet>, FsError> {
    let count = primary[1] as usize;
    if !(2..=MAX_SECONDARY).contains(&count) {
        return Ok(None);
    }
    let mut slots = Vec::with_capacity(count + 1);
    let mut raw = Vec::with_capacity(count + 1);
    slots.push(pos);
    raw.push(*primary);
    for _ in 0..count {
        let Some((slot, entry)) = walker.next_entry(drive)? else {
            return Ok(None);
        };
        slots.push(slot);
        raw.push(entry);
    }
    if raw[1][0] != ENTRY_STREAM {
        return Ok(None);
    }
    let name_len = raw[1][3] as usize;
    if name_len == 0 || name_len > 255 {
        return Ok(None);
    }
    let name_entries = name_len.div_ceil(15);
    if name_entries + 1 != count {
        return Ok(None);
    }
    for entry in raw.iter().skip(2) {
        if entry[0] != ENTRY_NAME {
            return Ok(None);
        }
    }
    let expected = u16::from_le_bytes([primary[2], primary[3]]);
    if entry::checksum(&raw) != expected {
        return Ok(None);
    }

    let mut name = Vec::with_capacity(name_len);
    for entry in raw.iter().skip(2) {
        for unit in 0..15 {
            if name.len() == name_len {
                break;
            }
            let at = 2 + unit * 2;
            name.push(u16::from_le_bytes([entry[at], entry[at + 1]]));
        }
    }

    let attributes = u16::from_le_bytes([primary[4], primary[5]]);
    let flags = raw[1][1];
    let valid_len = u64::from_le_bytes(raw[1][8..16].try_into().unwrap());
    let first_cluster = u32::from_le_bytes(raw[1][20..24].try_into().unwrap());
    let data_len = u64::from_le_bytes(raw[1][24..32].try_into().unwrap());
    let no_fat_chain = flags & FLAG_NO_FAT_CHAIN != 0 && flags & FLAG_ALLOCATION != 0;
    if data_len > layout.capacity_bytes() {
        return Err(FsError::Corrupt);
    }
    if data_len > 0 && !layout.valid_cluster(first_cluster) {
        return Ok(None);
    }
    let first_cluster = if data_len == 0 { 0 } else { first_cluster };
    Ok(Some(EntrySet {
        pos,
        slots,
        raw,
        attributes,
        first_cluster,
        data_len,
        valid_len: valid_len.min(data_len),
        no_fat_chain,
        name,
    }))
}

pub fn find_set(
    drive: &dyn BlockDevice,
    layout: &Layout,
    upcase: &UpCase,
    stream: Stream,
    name: &str,
) -> Result<Option<EntrySet>, FsError> {
    let query = string_to_utf16(name);
    let mut found = None;
    walk_sets(drive, layout, stream, |set| {
        if upcase.eq(&set.name, &query) {
            found = Some(set.clone());
            return Ok(false);
        }
        Ok(true)
    })?;
    Ok(found)
}

pub fn read_set_at(
    drive: &dyn BlockDevice,
    layout: &Layout,
    stream: Stream,
    pos: EntryPos,
) -> Result<Option<EntrySet>, FsError> {
    let mut walker = DirWalker::new(stream, *layout);
    let mut seen = 0u64;
    while let Some((slot, entry)) = walker.next_entry(drive)? {
        seen += 1;
        if seen > MAX_ENTRIES || entry[0] == ENTRY_END {
            break;
        }
        if slot == pos && entry[0] == ENTRY_FILE {
            return read_set(drive, layout, &mut walker, slot, &entry);
        }
    }
    Ok(None)
}

pub struct SlotRun {
    pub slots: Vec<EntryPos>,
    pub tail: Option<EntryPos>,
    pub at_end: bool,
}

pub fn find_free_run(
    drive: &dyn BlockDevice,
    layout: &Layout,
    stream: Stream,
    needed: u32,
) -> Result<Option<SlotRun>, FsError> {
    let mut walker = DirWalker::new(stream, *layout);
    let mut slots = Vec::new();
    let mut at_end = false;
    let mut seen = 0u64;
    while let Some((pos, entry)) = walker.next_entry(drive)? {
        seen += 1;
        if seen > MAX_ENTRIES {
            break;
        }
        if entry::is_free(&entry) {
            if slots.is_empty() {
                at_end = entry[0] == ENTRY_END;
            }
            slots.push(pos);
            if slots.len() as u32 == needed {
                let tail = walker.next_entry(drive)?.map(|(slot, _)| slot);
                return Ok(Some(SlotRun {
                    slots,
                    tail,
                    at_end,
                }));
            }
        } else {
            slots.clear();
            at_end = false;
        }
    }
    Ok(None)
}

pub fn write_entry(
    drive: &dyn BlockDevice,
    pos: EntryPos,
    entry: &[u8; 32],
) -> Result<(), FsError> {
    let mut buf = [0u8; 512];
    drive.read_sector(pos.lba, &mut buf)?;
    let at = pos.index as usize * 32;
    buf[at..at + 32].copy_from_slice(entry);
    drive.write_sector(pos.lba, &buf)
}

pub fn write_set(
    drive: &dyn BlockDevice,
    slots: &[EntryPos],
    entries: &[[u8; 32]],
) -> Result<(), FsError> {
    for (pos, entry) in slots.iter().zip(entries.iter()) {
        write_entry(drive, *pos, entry)?;
    }
    Ok(())
}

pub fn stream_flags(stream: Stream) -> u8 {
    if stream.data_len == 0 || stream.first_cluster < 2 {
        return 0;
    }
    FLAG_ALLOCATION
        | if stream.no_fat_chain {
            FLAG_NO_FAT_CHAIN
        } else {
            0
        }
}

pub fn build_set(
    name: &[u16],
    hash: u16,
    attributes: u16,
    stream: Stream,
) -> Vec<[u8; 32]> {
    let name_count = name.len().div_ceil(15);
    let mut entries = Vec::with_capacity(2 + name_count);
    let now = entry::timestamp();
    let mut primary = [0u8; 32];
    primary[0] = ENTRY_FILE;
    primary[1] = (1 + name_count) as u8;
    primary[4..6].copy_from_slice(&attributes.to_le_bytes());
    primary[8..12].copy_from_slice(&now.to_le_bytes());
    primary[12..16].copy_from_slice(&now.to_le_bytes());
    primary[16..20].copy_from_slice(&now.to_le_bytes());
    entries.push(primary);

    let mut secondary = [0u8; 32];
    secondary[0] = ENTRY_STREAM;
    secondary[1] = stream_flags(stream);
    secondary[3] = name.len() as u8;
    secondary[4..6].copy_from_slice(&hash.to_le_bytes());
    secondary[8..16].copy_from_slice(&stream.valid_len.to_le_bytes());
    secondary[20..24].copy_from_slice(&stream.first_cluster.to_le_bytes());
    secondary[24..32].copy_from_slice(&stream.data_len.to_le_bytes());
    entries.push(secondary);

    for chunk in name.chunks(15) {
        let mut name_entry = [0u8; 32];
        name_entry[0] = ENTRY_NAME;
        for (index, unit) in chunk.iter().enumerate() {
            let at = 2 + index * 2;
            name_entry[at..at + 2].copy_from_slice(&unit.to_le_bytes());
        }
        entries.push(name_entry);
    }

    let sum = entry::checksum(&entries);
    entries[0][2..4].copy_from_slice(&sum.to_le_bytes());
    entries
}

pub fn refresh_stream(raw: &mut [[u8; 32]], stream: Stream) {
    raw[1][1] = stream_flags(stream);
    raw[1][8..16].copy_from_slice(&stream.valid_len.to_le_bytes());
    raw[1][20..24].copy_from_slice(&stream.first_cluster.to_le_bytes());
    raw[1][24..32].copy_from_slice(&stream.data_len.to_le_bytes());
    let sum = entry::checksum(raw);
    raw[0][2..4].copy_from_slice(&sum.to_le_bytes());
}

#[derive(Clone, Copy, Debug)]
pub struct RootAttr {
    pub first_cluster: u32,
    pub data_len: u64,
}

pub fn find_root_attr(
    drive: &dyn BlockDevice,
    layout: &Layout,
    root: Stream,
    kind: u8,
    flags: Option<u8>,
) -> Result<Option<RootAttr>, FsError> {
    let mut walker = DirWalker::new(root, *layout);
    let mut seen = 0u64;
    while let Some((_, entry)) = walker.next_entry(drive)? {
        seen += 1;
        if seen > MAX_ENTRIES || entry[0] == ENTRY_END {
            break;
        }
        if entry[0] != kind {
            continue;
        }
        if flags.is_some_and(|value| entry[1] != value) {
            continue;
        }
        let first = u32::from_le_bytes(entry[20..24].try_into().unwrap());
        let len = u64::from_le_bytes(entry[24..32].try_into().unwrap());
        if len > layout.capacity_bytes() || (len > 0 && !layout.valid_cluster(first)) {
            return Err(FsError::Corrupt);
        }
        return Ok(Some(RootAttr {
            first_cluster: first,
            data_len: len,
        }));
    }
    Ok(None)
}

pub fn volume_label(
    drive: &dyn BlockDevice,
    layout: &Layout,
    root: Stream,
) -> Result<Option<String>, FsError> {
    let mut walker = DirWalker::new(root, *layout);
    let mut seen = 0u64;
    while let Some((_, entry)) = walker.next_entry(drive)? {
        seen += 1;
        if seen > MAX_ENTRIES || entry[0] == ENTRY_END {
            break;
        }
        if entry[0] != ENTRY_VOLUME_LABEL {
            continue;
        }
        let count = (entry[1] as usize).min(11);
        if count == 0 {
            return Ok(None);
        }
        let units: Vec<u16> = entry[2..2 + count * 2]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let text = utf16_to_string(&units);
        let text = text.trim();
        if text.is_empty() {
            return Ok(None);
        }
        return Ok(Some(String::from(text)));
    }
    Ok(None)
}

pub fn root_stream(first_cluster: u32) -> Stream {
    Stream {
        first_cluster,
        data_len: u64::MAX,
        valid_len: u64::MAX,
        no_fat_chain: false,
    }
}
