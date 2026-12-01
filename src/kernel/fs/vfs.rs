use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use crate::kernel::drivers::block::{detect_devices, BlockDevice};
use crate::kernel::fs::detect::FsKind;
use crate::kernel::fs::entry::{self, FsEntry, NodeId};
use crate::kernel::fs::fat::FatFs;
use crate::kernel::fs::exfat::ExFat;
use crate::kernel::fs::ntfs::Ntfs;
use crate::kernel::fs::partition::{
    choose_default, scan_partitions, PartitionInfo, PartitionKind,
};
use crate::kernel::fs::path::{self, PathSpec};
use crate::kernel::fs::volume::{FileReader, FileSystem};
use crate::kernel::fs::FsError;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::timer;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BootVolume {
    pub start_lba: u32,
    pub sectors: u32,
    pub signature: [u8; 16],
    pub is_gpt: bool,
}

struct Mount {
    drive_idx: usize,
    part: PartitionInfo,
    fs: Box<dyn FileSystem>,
    writable: bool,
}

pub struct VfsManager {
    drives: Vec<Box<dyn BlockDevice>>,
    boot_volume: Option<BootVolume>,
    boot_drive_id: Option<u8>,
    mounts: Vec<Mount>,
    current_mount: usize,
    current_dir: NodeId,
    path_segments: Vec<(String, NodeId)>,
}

impl VfsManager {
    pub fn init(boot_volume: Option<BootVolume>) -> Self {
        let drives = detect_devices();
        let resolved = Self::resolve_boot_drive(&drives, boot_volume);
        let mut vfs = Self {
            drives,
            boot_volume,
            boot_drive_id: resolved.as_ref().map(|(id, _)| *id),
            mounts: Vec::new(),
            current_mount: 0,
            current_dir: 0,
            path_segments: Vec::new(),
        };

        if let Some((id, fs)) = resolved {
            if let Some(index) = vfs.drives.iter().position(|drive| drive.id() == id) {
                let drive = &vfs.drives[index];
                let part = boot_partition(drive.as_ref(), &fs);
                let root = fs.root();
                vfs.mounts.push(Mount {
                    drive_idx: index,
                    part,
                    fs: Box::new(fs),
                    writable: true,
                });
                vfs.current_mount = 0;
                vfs.current_dir = root;
                bootlog::log(&format!("VFS: drive {} mounted from boot scan\n", id));
                return vfs;
            }
        }

        if !vfs.drives.is_empty() {
            let _ = vfs.mount_drive(0);
        }

        vfs
    }

    fn resolve_boot_drive(
        drives: &[Box<dyn BlockDevice>],
        volume: Option<BootVolume>,
    ) -> Option<(u8, FatFs)> {
        let mut by_volume = None;
        let mut by_marker = None;
        for drive in drives {
            let id = drive.id();
            let started = timer::uptime_ms();
            let fs = match FatFs::open(drive.as_ref()) {
                Ok(fs) => fs,
                Err(error) => {
                    bootlog::log(&format!(
                        "VFS: drive {}: no FAT after {} ms ({:?})\n",
                        id,
                        timer::uptime_ms().wrapping_sub(started),
                        error
                    ));
                    continue;
                }
            };
            let open_ms = timer::uptime_ms().wrapping_sub(started);
            let started = timer::uptime_ms();
            let has_marker = fs
                .list_directory(drive.as_ref(), 0)
                .map(|entries| {
                    entries
                        .iter()
                        .any(|file| crate::kernel::fs::name_matches(&file.name, "MINDOS.ID"))
                })
                .unwrap_or(false);
            let matches_volume = volume
                .as_ref()
                .map(|volume| FatFs::volume_matches(drive.as_ref(), volume))
                .unwrap_or(false);
            bootlog::log(&format!(
                "VFS: drive {}: FAT open {} ms, scan {} ms, marker={} volume={}\n",
                id,
                open_ms,
                timer::uptime_ms().wrapping_sub(started),
                if has_marker { "yes" } else { "no" },
                if matches_volume { "yes" } else { "no" }
            ));
            if matches_volume && has_marker {
                return Some((id, fs));
            }
            if matches_volume && by_volume.is_none() {
                by_volume = Some((id, fs.clone()));
            }
            if has_marker && by_marker.is_none() {
                by_marker = Some((id, fs));
            }
        }
        by_volume.or(by_marker)
    }

    pub fn drives(&self) -> &[Box<dyn BlockDevice>] {
        &self.drives
    }

    pub fn online_ids(&self) -> Vec<u8> {
        self.drives
            .iter()
            .filter(|drive| drive.is_online())
            .map(|drive| drive.id())
            .collect()
    }

    pub fn boot_drive_id(&self) -> Option<u8> {
        self.boot_drive_id
    }

    pub fn rescan_usb(&mut self) {
        let base = self.drives.iter().filter(|drive| !drive.is_removable()).count() as u8;
        let devices = crate::kernel::drivers::usb::msc::detect(base);
        let mut added = 0usize;
        for device in devices {
            match self.drives.iter().position(|drive| drive.id() == device.id()) {
                Some(index) => self.drives[index] = device,
                None => {
                    self.drives.push(device);
                    added += 1;
                }
            }
        }
        let rebound = self.rebind_boot_drive();
        self.rebind_current();
        bootlog::log(&format!(
            "VFS: USB rescan, {} drive(s), {} new\n",
            self.drives.len(),
            added
        ));
        crate::kernel::drivers::usb::events::record_vfs(self.drives.len(), added, rebound);
    }

    fn boot_drive_online(&self) -> bool {
        self.boot_drive_id
            .and_then(|id| self.drives.iter().find(|drive| drive.id() == id))
            .is_some_and(|drive| drive.is_online())
    }

    fn rebind_boot_drive(&mut self) -> Option<u8> {
        if self.boot_drive_online() {
            return None;
        }
        let previous = self.boot_drive_id;
        let (id, fs) = Self::resolve_boot_drive(&self.drives, self.boot_volume)?;
        let index = self.drives.iter().position(|drive| drive.id() == id)?;
        let drive = self.drives.get(index)?;
        let part = boot_partition(drive.as_ref(), &fs);
        let root = fs.root();
        self.boot_drive_id = Some(id);
        self.mounts.retain(|mount| mount.drive_idx != index);
        self.mounts.push(Mount {
            drive_idx: index,
            part,
            fs: Box::new(fs),
            writable: true,
        });
        self.current_mount = self.mounts.len() - 1;
        self.current_dir = root;
        self.path_segments.clear();
        bootlog::log(&format!(
            "VFS: boot volume rebound {} -> {}\n",
            (b'A' + previous.unwrap_or(0) % 26) as char,
            (b'A' + id % 26) as char
        ));
        Some(id)
    }

    fn rebind_current(&mut self) {
        let Some(mount) = self.mounts.get(self.current_mount) else {
            return;
        };
        let Some(drive) = self.drives.get(mount.drive_idx) else {
            return;
        };
        if drive.is_online() {
            return;
        }
        let idx = mount.drive_idx;
        if let Ok(()) = self.mount_drive(idx) {
            bootlog::log("VFS: current drive rebound after rescan\n");
        }
    }

    pub fn current_drive(&self) -> Option<&dyn BlockDevice> {
        let mount = self.mounts.get(self.current_mount)?;
        self.drives.get(mount.drive_idx).map(|d| d.as_ref())
    }

    #[allow(dead_code)]
    pub fn mounted_fs(&self) -> Option<&dyn FileSystem> {
        self.mounts.get(self.current_mount).map(|mount| mount.fs.as_ref())
    }

    pub fn current_partition(&self) -> Option<PartitionInfo> {
        self.mounts.get(self.current_mount).map(|mount| mount.part)
    }

    pub fn mounted_partition(&self, drive_id: u8) -> Option<PartitionInfo> {
        let index = self.drives.iter().position(|drive| drive.id() == drive_id)?;
        let position = self.preferred_mount(index)?;
        self.mounts.get(position).map(|mount| mount.part)
    }

    fn preferred_mount(&self, drive_idx: usize) -> Option<usize> {
        if self
            .mounts
            .get(self.current_mount)
            .is_some_and(|mount| mount.drive_idx == drive_idx)
        {
            return Some(self.current_mount);
        }
        self.mounts
            .iter()
            .rposition(|mount| mount.drive_idx == drive_idx)
    }

    fn drive_index(&self, drive_id: u8) -> Result<usize, FsError> {
        self.drives
            .iter()
            .position(|drive| drive.id() == drive_id)
            .ok_or(FsError::DriveNotFound)
    }

    fn mount_partition_at(
        &mut self,
        drive_idx: usize,
        part: &PartitionInfo,
    ) -> Result<usize, FsError> {
        if let Some(position) = self
            .mounts
            .iter()
            .position(|mount| mount.drive_idx == drive_idx && mount.part.number == part.number)
        {
            return Ok(position);
        }
        let drive = self.drives.get(drive_idx).ok_or(FsError::DriveNotFound)?;
        let fs = open_partition(drive.as_ref(), part)?;
        let kind = fs.kind().label();
        let writable = fs.is_writable() && part.kind != PartitionKind::Esp;
        bootlog::log(&format!(
            "VFS: drive {} mounted {}, partition {} at LBA {}\n",
            drive.id(),
            kind,
            part.number,
            part.start_lba
        ));
        self.mounts.push(Mount {
            drive_idx,
            part: *part,
            fs,
            writable,
        });
        Ok(self.mounts.len() - 1)
    }

    fn ensure_mount(&mut self, drive_idx: usize) -> Result<usize, FsError> {
        if let Some(position) = self.preferred_mount(drive_idx) {
            return Ok(position);
        }
        self.mount_default(drive_idx)
    }

    fn mount_default(&mut self, drive_idx: usize) -> Result<usize, FsError> {
        let drive = self.drives.get(drive_idx).ok_or(FsError::DriveNotFound)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        let parts = scan_partitions(drive.as_ref());
        let part = choose_default(&parts).ok_or(FsError::UnsupportedFs)?;
        self.mount_partition_at(drive_idx, &part)
    }

    pub fn mount_drive(&mut self, idx: usize) -> Result<(), FsError> {
        let boot = self
            .drives
            .get(idx)
            .is_some_and(|drive| Some(drive.id()) == self.boot_drive_id);
        let reusable = self
            .preferred_mount(idx)
            .filter(|position| boot || !self.mounts[*position].part.is_system());
        let position = match reusable {
            Some(position) => position,
            None => self.mount_default(idx)?,
        };
        self.select_mount(position);
        Ok(())
    }

    pub fn mount_partition(&mut self, drive_id: u8, number: u32) -> Result<(), FsError> {
        let idx = self.drive_index(drive_id)?;
        let drive = self.drives.get(idx).ok_or(FsError::DriveNotFound)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        let parts = scan_partitions(drive.as_ref());
        let part = parts
            .iter()
            .find(|part| part.number == number)
            .copied()
            .ok_or(FsError::PartitionNotFound)?;
        if part.fs == FsKind::BitLocker {
            return Err(FsError::Encrypted);
        }
        if !part.is_readable() {
            return Err(FsError::UnsupportedFs);
        }
        let position = self.mount_partition_at(idx, &part)?;
        self.select_mount(position);
        Ok(())
    }

    #[allow(dead_code)]
    pub fn set_writable(&mut self, drive_id: u8, writable: bool) -> Result<(), FsError> {
        let idx = self
            .drives
            .iter()
            .position(|drive| drive.id() == drive_id)
            .ok_or(FsError::DriveNotFound)?;
        let position = self
            .mounts
            .iter()
            .position(|mount| mount.drive_idx == idx)
            .ok_or(FsError::NoMount)?;
        if writable && !self.mounts[position].fs.is_writable() {
            return Err(FsError::ReadOnlyFs);
        }
        self.mounts[position].writable = writable;
        Ok(())
    }

    fn select_mount(&mut self, index: usize) {
        let Some(mount) = self.mounts.get(index) else {
            return;
        };
        self.current_mount = index;
        self.current_dir = mount.fs.root();
        self.path_segments.clear();
    }

    pub fn switch_drive(&mut self, drive_id: u8) -> Result<(), FsError> {
        let found = self.drives.iter().position(|d| d.id() == drive_id);
        match found {
            Some(idx) => self.mount_drive(idx),
            None => Err(FsError::DriveNotFound),
        }
    }

    pub fn current_path(&self) -> String {
        let id = self.current_drive().map(|d| d.id()).unwrap_or(0);
        path::join(id, &self.path_segments)
    }

    fn mount_for(&mut self, spec: &PathSpec) -> Result<usize, FsError> {
        match spec.drive {
            Some(id) => {
                if self.current_drive().is_some_and(|drive| drive.id() == id) {
                    return Ok(self.current_mount);
                }
                let idx = self.drive_index(id)?;
                self.ensure_mount(idx)
            }
            None => {
                if self.mounts.get(self.current_mount).is_none() {
                    return Err(FsError::NoMount);
                }
                Ok(self.current_mount)
            }
        }
    }

    fn mount_writable(&self, mount: usize) -> bool {
        self.mounts
            .get(mount)
            .is_some_and(|mount| mount.writable && mount.fs.is_writable())
    }

    fn resolve_at(&self, mount: usize, spec: &PathSpec) -> Result<path::Resolved, FsError> {
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        let mut cwd = entry.fs.root();
        let mut stack: &[(String, NodeId)] = &[];
        if mount == self.current_mount {
            cwd = self.current_dir;
            stack = self.path_segments.as_slice();
        }
        path::resolve(entry.fs.as_ref(), drive.as_ref(), cwd, stack, spec)
    }

    fn ensure_dir_at(&self, mount: usize, spec: &PathSpec) -> Result<path::Resolved, FsError> {
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        let mut cwd = entry.fs.root();
        let mut stack: &[(String, NodeId)] = &[];
        if mount == self.current_mount {
            cwd = self.current_dir;
            stack = self.path_segments.as_slice();
        }
        path::ensure_dir(entry.fs.as_ref(), drive.as_ref(), cwd, stack, spec)
    }

    fn display_path(&self, mount: usize, stack: &[(String, NodeId)]) -> String {
        let id = self
            .mounts
            .get(mount)
            .and_then(|mount| self.drives.get(mount.drive_idx))
            .map(|drive| drive.id())
            .unwrap_or(0);
        path::join(id, stack)
    }

    pub fn list_dir(&self) -> Result<Vec<FsEntry>, FsError> {
        let drive = self.current_drive().ok_or(FsError::NoDrive)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        let mount = self.mounts.get(self.current_mount).ok_or(FsError::NoMount)?;
        let mut entries = mount.fs.read_dir(drive, self.current_dir)?;
        entry::sort_for_listing(&mut entries);
        Ok(entries)
    }

    pub fn list_dir_at(&mut self, target: &str) -> Result<(String, Vec<FsEntry>), FsError> {
        let spec = path::parse(target);
        let mount = self.mount_for(&spec)?;
        let resolved = self.resolve_at(mount, &spec)?;
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        let mut entries = entry.fs.read_dir(drive.as_ref(), resolved.dir)?;
        entry::sort_for_listing(&mut entries);
        let path = self.display_path(mount, &resolved.stack);
        Ok((path, entries))
    }

    pub fn change_dir(&mut self, target: &str) -> Result<(), FsError> {
        let spec = path::parse(target);
        let mount = self.mount_for(&spec)?;
        let resolved = self.resolve_at(mount, &spec)?;
        self.current_mount = mount;
        self.current_dir = resolved.dir;
        self.path_segments = resolved.stack;
        Ok(())
    }

    pub fn open_file(&mut self, target: &str) -> Result<Box<dyn FileReader>, FsError> {
        let spec = path::parse(target);
        if spec.trailing_sep {
            return Err(FsError::NotFound);
        }
        let (parent, name) = path::split_parent(&spec).ok_or(FsError::NotFound)?;
        let mount = self.mount_for(&spec)?;
        let resolved = self.resolve_at(mount, &parent)?;
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        let found = entry.fs.lookup(drive.as_ref(), resolved.dir, &name)?;
        if found.is_dir {
            return Err(FsError::NotFound);
        }
        entry.fs.open(drive.as_ref(), &found)
    }

    pub fn write_file(&mut self, target: &str, data: &[u8]) -> Result<(), FsError> {
        let spec = path::parse(target);
        if spec.trailing_sep {
            return Err(FsError::NotFound);
        }
        let (parent, name) = path::split_parent(&spec).ok_or(FsError::NotFound)?;
        let mount = self.mount_for(&spec)?;
        if !self.mount_writable(mount) {
            return Err(FsError::ReadOnly);
        }
        let resolved = self.resolve_at(mount, &parent)?;
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        entry.fs.write_file(drive.as_ref(), resolved.dir, &name, data)
    }

    pub fn delete_file(&mut self, target: &str) -> Result<(), FsError> {
        let spec = path::parse(target);
        if spec.trailing_sep {
            return Err(FsError::NotFound);
        }
        let (parent, name) = path::split_parent(&spec).ok_or(FsError::NotFound)?;
        let mount = self.mount_for(&spec)?;
        if !self.mount_writable(mount) {
            return Err(FsError::ReadOnly);
        }
        let resolved = self.resolve_at(mount, &parent)?;
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        entry.fs.delete_file(drive.as_ref(), resolved.dir, &name)
    }

    pub fn create_dir(&mut self, target: &str) -> Result<String, FsError> {
        let spec = path::parse(target);
        let (parent, name) = path::split_parent(&spec).ok_or(FsError::InvalidName)?;
        let mount = self.mount_for(&spec)?;
        if !self.mount_writable(mount) {
            return Err(FsError::ReadOnly);
        }
        let resolved = self.ensure_dir_at(mount, &parent)?;
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        match entry.fs.lookup(drive.as_ref(), resolved.dir, &name) {
            Ok(_) => return Err(FsError::Exists),
            Err(FsError::NotFound) => {}
            Err(err) => return Err(err),
        }
        entry.fs.create_dir(drive.as_ref(), resolved.dir, &name)?;
        let mut stack = resolved.stack;
        stack.push((name, resolved.dir));
        Ok(self.display_path(mount, &stack))
    }

    pub fn write_boot_log(&self, data: &[u8]) -> Result<(), FsError> {
        let boot_id = self.boot_drive_id.ok_or(FsError::NoBootVolume)?;
        let drive = self
            .drives
            .iter()
            .find(|drive| drive.id() == boot_id)
            .ok_or(FsError::NoBootVolume)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        let fs = FatFs::open(drive.as_ref())?;
        let tail = match self.boot_volume {
            Some(volume) => format!(
                "BOOT: boot volume: LBA {}, sectors {}, gpt {}\nBOOT: log written to boot volume, drive {} at LBA {}\n",
                volume.start_lba,
                volume.sectors,
                volume.is_gpt as u8,
                (b'A' + drive.id() % 26) as char,
                volume.start_lba
            ),
            None => format!(
                "BOOT: boot volume identity unavailable\nBOOT: log written to boot volume, drive {}\n",
                (b'A' + drive.id() % 26) as char
            ),
        };
        let mut payload = Vec::with_capacity(data.len() + tail.len());
        payload.extend_from_slice(data);
        payload.extend_from_slice(tail.as_bytes());
        let started = timer::uptime_ms();
        fs.write_file(drive.as_ref(), 0, "BOOT.LOG", &payload)?;
        bootlog::log(&format!(
            "BOOT: log saved in {} ms\n",
            timer::uptime_ms().wrapping_sub(started)
        ));
        bootlog::log(&tail);
        Ok(())
    }

    pub fn read_next(
        &self,
        reader: &mut dyn FileReader,
        buf: &mut [u8],
    ) -> Result<usize, FsError> {
        let drive = self.current_drive().ok_or(FsError::NoDrive)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        reader.read(drive, buf)
    }
}

fn boot_partition(drive: &dyn BlockDevice, fs: &FatFs) -> PartitionInfo {
    scan_partitions(drive)
        .into_iter()
        .find(|part| part.start_lba == fs.part_start_lba)
        .unwrap_or(PartitionInfo {
            start_lba: fs.part_start_lba,
            sectors: drive.sectors(),
            kind: if fs.part_start_lba == 0 {
                PartitionKind::Fat
            } else {
                PartitionKind::BasicData
            },
            fs: FsKind::Fat,
            is_gpt: false,
            number: 0,
            signature: [0u8; 16],
        })
}

fn open_partition(
    drive: &dyn BlockDevice,
    part: &PartitionInfo,
) -> Result<Box<dyn FileSystem>, FsError> {
    match part.fs {
        FsKind::Fat => {
            let fs = if part.start_lba == 0 {
                FatFs::open(drive)?
            } else {
                FatFs::open_at(drive, part.start_lba, part.sectors)?
            };
            Ok(Box::new(fs))
        }
        FsKind::Ntfs => {
            let fs = Ntfs::open_at(drive, part.start_lba, part.sectors)?;
            Ok(Box::new(fs))
        }
        FsKind::ExFat => {
            let fs = ExFat::open_at(drive, part.start_lba, part.sectors)?;
            Ok(Box::new(fs))
        }
        FsKind::BitLocker => Err(FsError::Encrypted),
        FsKind::Unknown => Err(FsError::UnsupportedFs),
    }
}
