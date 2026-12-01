use alloc::string::String;

pub type NodeId = u64;

#[derive(Clone, Debug)]
pub struct FsEntry {
    pub name: String,
    pub short_name: String,
    pub is_dir: bool,
    pub size: u64,
    pub node: NodeId,
}

impl FsEntry {
    pub fn new(name: String, short_name: String, is_dir: bool, size: u64, node: NodeId) -> Self {
        Self {
            name,
            short_name,
            is_dir,
            size,
            node,
        }
    }
}

pub fn dir_node(cluster: u32) -> NodeId {
    ((cluster as u64) << 1) | 1
}

pub fn file_node(cluster: u32) -> NodeId {
    (cluster as u64) << 1
}

pub fn node_cluster(node: NodeId) -> u32 {
    (node >> 1) as u32
}

pub fn sort_for_listing(entries: &mut [FsEntry]) {
    entries.sort_by_cached_key(|entry| {
        (
            !entry.is_dir,
            entry.name.to_lowercase(),
            entry.name.clone(),
        )
    });
}
