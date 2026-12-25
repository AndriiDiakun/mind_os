mod clusters;
mod bitmap;
mod boot;
mod dir;
mod entry;
mod fat;
mod file;
mod fs;
mod layout;
mod stream;
mod upcase;
mod write;
mod writer;

use core::cell::RefCell;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::entry::NodeId;
use crate::kernel::fs::FsError;
use crate::kernel::utils::bootlog;
use bitmap::Bitmap;
use dir::EntryPos;
use layout::Layout;
use stream::Stream;
use upcase::UpCase;

const ROOT_NODE: NodeId = 0;
const MAX_NODES: usize = 4096;

#[derive(Clone)]
struct Node {
    parent: Option<(Stream, EntryPos)>,
    stream: Stream,
    is_dir: bool,
}

pub struct ExFat {
    layout: Layout,
    bitmap: Bitmap,
    upcase: UpCase,
    root: Stream,
    nodes: RefCell<Vec<Node>>,
}

pub fn volume_label_at(drive: &dyn BlockDevice, part_start: u32) -> Option<String> {
    let mut sector = [0u8; 512];
    drive.read_sector(part_start, &mut sector).ok()?;
    let boot = boot::parse(&sector).ok()?;
    let layout = Layout::new(part_start, &boot).ok()?;
    let root = dir::root_stream(boot.root_cluster);
    dir::volume_label(drive, &layout, root).ok().flatten()
}

impl ExFat {
    pub fn open_at(
        drive: &dyn BlockDevice,
        part_start: u32,
        part_total: u32,
    ) -> Result<Self, FsError> {
        let mut sector = [0u8; 512];
        drive.read_sector(part_start, &mut sector)?;
        let boot = boot::parse(&sector)?;
        let layout = Layout::new(part_start, &boot)?;
        let available = drive
            .sectors()
            .saturating_sub(part_start);
        let limit = if part_total == 0 {
            available
        } else {
            part_total.min(available)
        };
        let volume_end = layout
            .cluster_heap_lba
            .checked_sub(part_start)
            .and_then(|base| {
                base.checked_add(
                    layout
                        .cluster_count
                        .checked_mul(layout.sectors_per_cluster)?,
                )
            })
            .ok_or(FsError::Corrupt)?;
        if limit == 0 || volume_end > limit {
            return Err(FsError::Corrupt);
        }
        let root = dir::root_stream(boot.root_cluster);
        let active = if boot.number_of_fats == 2 {
            (boot.volume_flags & 1) as u8
        } else {
            0
        };
        let Some(bitmap_attr) = dir::find_root_attr(
            drive,
            &layout,
            root,
            entry::ENTRY_BITMAP,
            Some(active),
        )? else {
            return Err(FsError::Corrupt);
        };
        let required = (boot.cluster_count as u64 + 7) / 8;
        if bitmap_attr.data_len < required || bitmap_attr.data_len > layout.capacity_bytes() {
            return Err(FsError::Corrupt);
        }
        let bitmap = Bitmap::new(bitmap_attr.first_cluster, bitmap_attr.data_len)?;
        let upcase = match dir::find_root_attr(drive, &layout, root, entry::ENTRY_UPCASE, None)? {
            Some(attr) => UpCase::load(drive, &layout, attr.first_cluster, attr.data_len)?,
            None => UpCase::fallback(),
        };
        let nodes = vec![Node {
            parent: None,
            stream: root,
            is_dir: true,
        }];
        bootlog::log(&format!(
            "exFAT: mounted at LBA {}, cluster {}, root {}, clusters {}, bitmap {}, upcase {}\n",
            part_start,
            boot.cluster_size,
            boot.root_cluster,
            boot.cluster_count,
            bitmap_attr.data_len,
            upcase.len()
        ));
        Ok(Self {
            layout,
            bitmap,
            upcase,
            root,
            nodes: RefCell::new(nodes),
        })
    }

    fn node(&self, node: NodeId) -> Result<Node, FsError> {
        self.nodes
            .borrow()
            .get(node as usize)
            .cloned()
            .ok_or(FsError::NotFound)
    }

    fn add_node(
        &self,
        parent: Option<(Stream, EntryPos)>,
        stream: Stream,
        is_dir: bool,
    ) -> Result<NodeId, FsError> {
        let mut nodes = self.nodes.borrow_mut();
        if let Some((_, pos)) = parent.as_ref() {
            let key = pos.key();
            let existing = nodes
                .iter()
                .enumerate()
                .skip(1)
                .find(|(_, node)| {
                    node.parent
                        .as_ref()
                        .map(|(_, slot)| slot.key() == key)
                        .unwrap_or(false)
                })
                .map(|(index, _)| index);
            if let Some(index) = existing {
                let node = &mut nodes[index];
                node.stream = stream;
                node.is_dir = is_dir;
                return Ok(index as NodeId);
            }
        }
        if nodes.len() >= MAX_NODES {
            return Err(FsError::NoSpace);
        }
        nodes.push(Node {
            parent,
            stream,
            is_dir,
        });
        Ok((nodes.len() - 1) as NodeId)
    }

    fn forget_node(&self, pos: EntryPos) {
        let key = pos.key();
        if let Some(entry) = self
            .nodes
            .borrow_mut()
            .iter_mut()
            .skip(1)
            .find(|node| {
                node.parent
                    .as_ref()
                    .map(|(_, slot)| slot.key() == key)
                    .unwrap_or(false)
            })
        {
            entry.parent = None;
        }
    }

    fn set_node_stream(&self, node: NodeId, stream: Stream) {
        if let Some(entry) = self.nodes.borrow_mut().get_mut(node as usize) {
            entry.stream = stream;
        }
    }

    fn update_node_at(&self, pos: EntryPos, stream: Stream) {
        let key = pos.key();
        if let Some(entry) = self
            .nodes
            .borrow_mut()
            .iter_mut()
            .skip(1)
            .find(|node| {
                node.parent
                    .as_ref()
                    .map(|(_, slot)| slot.key() == key)
                    .unwrap_or(false)
            })
        {
            entry.stream = stream;
        }
    }

    fn refresh_dir_entry(
        &self,
        drive: &dyn BlockDevice,
        dir_node: NodeId,
        stream: Stream,
    ) -> Result<(), FsError> {
        let node = self.node(dir_node)?;
        let Some((parent, pos)) = node.parent else {
            return Ok(());
        };
        let Some(set) = dir::read_set_at(drive, &self.layout, parent, pos)? else {
            return Err(FsError::Corrupt);
        };
        let mut raw = set.raw;
        dir::refresh_stream(&mut raw, stream);
        dir::write_set(drive, &set.slots, &raw)
    }
}
