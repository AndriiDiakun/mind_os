use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use crate::kernel::drivers::block::{
    detect_devices, BlockDevice, BudgetDevice, SharedDevice,
};
use crate::kernel::fs::context::{self, FileTarget, FsContext, MountKey};
use crate::kernel::fs::detect::FsKind;
use crate::kernel::fs::entry::{self, FsEntry, NodeId};
use crate::kernel::fs::fat::FatFs;
use crate::kernel::fs::exfat::ExFat;
use crate::kernel::fs::ntfs::Ntfs;
use crate::kernel::fs::partition::{
    choose_default, scan_partitions, PartitionInfo, PartitionKind,
};
use crate::kernel::fs::partition_label;
use crate::kernel::fs::path::{self, PathSpec};
use crate::kernel::fs::volume::{FileReader, FileSystem, FileWriter};
use crate::kernel::fs::FsError;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::timer;

const RECOVERY_MARKER: &str = "MINDOS.RCV";
const PROBE_BUDGET_MS: u64 = 2000;
const PROBE_RETRY_MS: u64 = 9000;
const MOUNT_BUDGET_MS: u64 = 6000;
const BOOT_OPEN_BUDGET_MS: u64 = 5000;
const PROBE_ACCESS_LIMIT: u32 = 512;
const MOUNT_ACCESS_LIMIT: u32 = 8192;
const BOOT_ACCESS_LIMIT: u32 = 512;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum ProbeState {
    #[default]
    Unknown,
    Ready,
    Stalled,
}

#[derive(Default)]
struct DriveProbe {
    parts: Vec<PartitionInfo>,
    labels: Vec<Option<String>>,
    state: ProbeState,
}

impl DriveProbe {
    fn known(&self) -> bool {
        self.state != ProbeState::Unknown
    }

    fn stalled(&self) -> bool {
        self.state == ProbeState::Stalled
    }
}

pub struct DriveInfo {
    pub id: u8,
    pub model: String,
    pub size_mb: u32,
    pub active: bool,
    pub mounted: Option<u32>,
    pub parts: Vec<PartitionInfo>,
    pub labels: Vec<Option<String>>,
    pub stalled: bool,
}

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

pub struct OpenFile {
    reader: Box<dyn FileReader>,
    drive: Arc<SharedDevice>,
}

impl OpenFile {
    pub fn size(&self) -> u64 {
        self.reader.size()
    }
}

pub struct OpenStream {
    drive: Arc<SharedDevice>,
    writer: Box<dyn FileWriter>,
    finished: bool,
}

impl OpenStream {
    pub fn write(&mut self, data: &[u8]) -> Result<usize, FsError> {
        self.writer.write(self.drive.as_ref(), data)
    }

    pub fn reserve(&mut self, size: u64) -> Result<(), FsError> {
        self.writer.reserve(self.drive.as_ref(), size)
    }

    pub fn finish(&mut self) -> Result<(), FsError> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        self.writer.finish(self.drive.as_ref())
    }
}

impl Drop for OpenStream {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

struct VfsState {
    drives: Vec<Arc<SharedDevice>>,
    probes: Vec<DriveProbe>,
    boot_volume: Option<BootVolume>,
    boot_drive_id: Option<u8>,
    mounts: Vec<Mount>,
    cwd: FsContext,
}

pub struct VfsManager {
    state: SpinMutex<VfsState>,
}

impl VfsManager {
    pub fn init(boot_volume: Option<BootVolume>, progress: &mut dyn FnMut()) -> Self {
        let drives: Vec<Arc<SharedDevice>> = detect_devices(progress)
            .into_iter()
            .map(SharedDevice::new)
            .collect();
        progress();
        let resolved = Self::resolve_boot_drive(&drives, boot_volume, progress);
        let slots = drives.len();
        let mut state = VfsState {
            drives,
            probes: (0..slots).map(|_| DriveProbe::default()).collect(),
            boot_volume,
            boot_drive_id: resolved.as_ref().map(|(id, _)| *id),
            mounts: Vec::new(),
            cwd: FsContext::default(),
        };

        if let Some((id, fs)) = resolved {
            if let Some(index) = state.drives.iter().position(|drive| drive.id() == id) {
                let drive = &state.drives[index];
                let probe = probe_device(drive.as_ref(), PROBE_BUDGET_MS, progress);
                let part = boot_partition(drive.as_ref(), &probe.parts, &fs);
                let root = fs.root();
                if let Some(slot) = state.probes.get_mut(index) {
                    *slot = probe;
                }
                state.mounts.push(Mount {
                    drive_idx: index,
                    part,
                    fs: Box::new(fs),
                    writable: true,
                });
                state.cwd = FsContext::new(
                    MountKey {
                        drive: id,
                        start_lba: part.start_lba,
                        number: part.number,
                    },
                    root,
                    Vec::new(),
                );
                bootlog::log(&format!("VFS: drive {} mounted from boot scan\n", id));
                return Self {
                    state: SpinMutex::new(state),
                };
            }
        }

        if !state.drives.is_empty() {
            let prefer = state.cwd.mount();
            let _ = state.mount_drive(0, prefer);
        }

        Self {
            state: SpinMutex::new(state),
        }
    }

    fn resolve_boot_drive(
        drives: &[Arc<SharedDevice>],
        volume: Option<BootVolume>,
        progress: &mut dyn FnMut(),
    ) -> Option<(u8, FatFs)> {
        let mut by_volume = None;
        let mut by_marker = None;
        for drive in drives {
            let id = drive.id();
            bootlog::log(&format!("VFS: checking drive {} ({})\n", id, drive.model()));
            progress();
            let started = timer::uptime_ms();
            let budget = BudgetDevice::new(drive.as_ref(), BOOT_OPEN_BUDGET_MS).limited(BOOT_ACCESS_LIMIT);
            let fs = match FatFs::open(&budget) {
                Ok(fs) => fs,
                Err(error) => {
                    bootlog::log(&format!(
                        "VFS: drive {}: no FAT after {} ms ({:?})\n",
                        id,
                        timer::uptime_ms().wrapping_sub(started),
                        error
                    ));
                    progress();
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
            progress();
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

    pub fn drives(&self) -> Vec<Arc<SharedDevice>> {
        self.state.lock().drives.clone()
    }

    pub fn online_ids(&self) -> Vec<u8> {
        self.state
            .lock()
            .drives
            .iter()
            .filter(|drive| drive.is_online())
            .map(|drive| drive.id())
            .collect()
    }

    pub fn boot_drive_id(&self) -> Option<u8> {
        self.state.lock().boot_drive_id
    }

    pub fn boot_context(&self) -> Option<FsContext> {
        let state = self.state.lock();
        let id = state.boot_drive_id?;
        let index = state.mounts.iter().position(|mount| {
            state
                .drives
                .get(mount.drive_idx)
                .is_some_and(|drive| drive.id() == id)
        })?;
        state.mount_context(index)
    }

    pub fn drive_info(&self, context: &FsContext) -> Vec<DriveInfo> {
        let (devices, current) = {
            let state = self.state.lock();
            let devices = state
                .drives
                .iter()
                .enumerate()
                .filter(|(_, drive)| drive.is_online())
                .map(|(index, drive)| (index, drive.clone()))
                .collect::<Vec<_>>();
            (devices, context.mount().drive)
        };
        for (index, device) in devices.iter() {
            self.ensure_probe(*index, device, PROBE_BUDGET_MS, false);
        }
        let state = self.state.lock();
        let mut list = Vec::with_capacity(devices.len());
        for (index, device) in devices {
            let Some(probe) = state.probes.get(index) else {
                continue;
            };
            list.push(DriveInfo {
                id: device.id(),
                model: String::from(device.model()),
                size_mb: device.size_mb(),
                active: device.id() == current,
                mounted: state
                    .mounted_partition(device.id(), context.mount())
                    .map(|part| part.number),
                parts: probe.parts.clone(),
                labels: probe.labels.clone(),
                stalled: probe.stalled(),
            });
        }
        list
    }

    fn ensure_probe(
        &self,
        index: usize,
        device: &Arc<SharedDevice>,
        budget_ms: u64,
        retry_stalled: bool,
    ) {
        {
            let state = self.state.lock();
            let known = state.probes.get(index).is_some_and(DriveProbe::known);
            let stalled = state.probes.get(index).is_some_and(DriveProbe::stalled);
            if known && !(retry_stalled && stalled) {
                return;
            }
        }
        let probe = probe_device(device.as_ref(), budget_ms, &mut || {});
        let mut state = self.state.lock();
        if !state
            .drives
            .get(index)
            .is_some_and(|current| Arc::ptr_eq(current, device))
        {
            return;
        }
        if let Some(slot) = state.probes.get_mut(index) {
            *slot = probe;
        }
    }

    fn probe_by_id(&self, drive_id: u8, budget_ms: u64, retry_stalled: bool) {
        let entry = {
            let state = self.state.lock();
            state
                .drives
                .iter()
                .enumerate()
                .find(|(_, drive)| drive.id() == drive_id)
                .map(|(index, drive)| (index, drive.clone()))
        };
        if let Some((index, device)) = entry {
            self.ensure_probe(index, &device, budget_ms, retry_stalled);
        }
    }

    pub fn rescan_usb(&self) {
        let base = self
            .state
            .lock()
            .drives
            .iter()
            .filter(|drive| !drive.is_removable())
            .count() as u8;
        let devices = crate::kernel::drivers::usb::msc::detect(base);
        let mut state = self.state.lock();
        let mut added = 0usize;
        for device in devices {
            let device = SharedDevice::new(device);
            match state
                .drives
                .iter()
                .position(|drive| drive.id() == device.id())
            {
                Some(index) => {
                    state.drives[index] = device;
                    if let Some(slot) = state.probes.get_mut(index) {
                        *slot = DriveProbe::default();
                    }
                }
                None => {
                    state.drives.push(device);
                    state.probes.push(DriveProbe::default());
                    added += 1;
                }
            }
        }
        let rebound = state.rebind_boot_drive();
        state.rebind_current();
        bootlog::log(&format!(
            "VFS: USB rescan, {} drive(s), {} new\n",
            state.drives.len(),
            added
        ));
        crate::kernel::drivers::usb::events::record_vfs(state.drives.len(), added, rebound);
    }

    pub fn current_context(&self) -> FsContext {
        self.state.lock().cwd.clone()
    }

    pub fn set_current_context(&self, context: FsContext) {
        self.state.lock().cwd = context;
    }

    pub fn current_drive(&self) -> Option<Arc<SharedDevice>> {
        self.state.lock().current_drive()
    }

    pub fn partition_of(&self, context: &FsContext) -> Option<PartitionInfo> {
        self.state.lock().partition_of(context.mount())
    }

    pub fn mount_partition_in(
        &self,
        context: &FsContext,
        drive_id: u8,
        number: u32,
    ) -> Result<FsContext, FsError> {
        self.probe_by_id(drive_id, PROBE_RETRY_MS, true);
        self.state
            .lock()
            .mount_partition_key(drive_id, number, context)
    }

    #[allow(dead_code)]
    pub fn set_writable(&self, drive_id: u8, writable: bool) -> Result<(), FsError> {
        self.state.lock().set_writable(drive_id, writable)
    }

    pub fn switch_drive(&self, drive_id: u8) -> Result<(), FsError> {
        self.probe_by_id(drive_id, PROBE_RETRY_MS, true);
        let mut state = self.state.lock();
        let prefer = state.cwd.mount();
        let next = state.switch_drive_key(drive_id, prefer)?;
        state.cwd = next;
        Ok(())
    }

    pub fn switch_drive_in(
        &self,
        context: &FsContext,
        drive_id: u8,
    ) -> Result<FsContext, FsError> {
        self.probe_by_id(drive_id, PROBE_RETRY_MS, true);
        self.state
            .lock()
            .switch_drive_key(drive_id, context.mount())
    }

    pub fn current_path(&self) -> String {
        self.state.lock().cwd.display()
    }

    pub fn list_dir_at(&self, target: &str) -> Result<(String, Vec<FsEntry>), FsError> {
        let mut state = self.state.lock();
        let context = state.cwd.clone();
        state.list_dir_at(&context, target)
    }

    pub fn list_dir_in(
        &self,
        context: &FsContext,
        target: &str,
    ) -> Result<(String, Vec<FsEntry>), FsError> {
        self.state.lock().list_dir_at(context, target)
    }

    pub fn change_dir(&self, target: &str) -> Result<(), FsError> {
        let mut state = self.state.lock();
        let context = state.cwd.clone();
        let next = state.change_dir_at(&context, target)?;
        state.cwd = next;
        Ok(())
    }

    pub fn change_dir_in(&self, context: &FsContext, target: &str) -> Result<FsContext, FsError> {
        self.state.lock().change_dir_at(context, target)
    }

    pub fn open_file(&self, target: &str) -> Result<Box<dyn FileReader>, FsError> {
        let handle = self.open_handle(target)?;
        Ok(handle.reader)
    }

    pub fn open_handle(&self, target: &str) -> Result<OpenFile, FsError> {
        let mut state = self.state.lock();
        let context = state.cwd.clone();
        state.open_handle(&context, target).map(|(_, handle)| handle)
    }

    pub fn open_handle_in(
        &self,
        context: &FsContext,
        target: &str,
    ) -> Result<(FileTarget, OpenFile), FsError> {
        self.state.lock().open_handle(context, target)
    }

    pub fn open_with_drive(
        &self,
        target: &str,
    ) -> Result<(Box<dyn FileReader>, Arc<SharedDevice>), FsError> {
        let handle = self.open_handle(target)?;
        Ok((handle.reader, handle.drive))
    }

    pub fn open_with_drive_in(
        &self,
        context: &FsContext,
        target: &str,
    ) -> Result<(Box<dyn FileReader>, Arc<SharedDevice>), FsError> {
        let handle = self.open_handle_in(context, target)?.1;
        Ok((handle.reader, handle.drive))
    }

    pub fn read_handle(
        &self,
        handle: &mut OpenFile,
        buf: &mut [u8],
    ) -> Result<usize, FsError> {
        handle.reader.read(handle.drive.as_ref(), buf)
    }

    pub fn read_handle_at(
        &self,
        handle: &mut OpenFile,
        offset: u64,
        buf: &mut [u8],
    ) -> Result<usize, FsError> {
        handle.reader.read_at(handle.drive.as_ref(), offset, buf)
    }

    pub fn read_file(&self, target: &str, limit: u64) -> Result<Vec<u8>, FsError> {
        let mut handle = self.open_handle(target)?;
        let mut data = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let count = self.read_handle(&mut handle, &mut chunk)?;
            if count == 0 {
                break;
            }
            if data.len() as u64 + count as u64 > limit {
                return Err(FsError::BufferTooSmall);
            }
            data.extend_from_slice(&chunk[..count]);
        }
        Ok(data)
    }

    pub fn read_file_in(
        &self,
        context: &FsContext,
        target: &str,
        limit: u64,
    ) -> Result<(FileTarget, Vec<u8>), FsError> {
        let (target, mut handle) = self.open_handle_in(context, target)?;
        let mut data = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let count = self.read_handle(&mut handle, &mut chunk)?;
            if count == 0 {
                break;
            }
            if data.len() as u64 + count as u64 > limit {
                return Err(FsError::BufferTooSmall);
            }
            data.extend_from_slice(&chunk[..count]);
        }
        Ok((target, data))
    }

    pub fn create_target_in(
        &self,
        context: &FsContext,
        target: &str,
    ) -> Result<FileTarget, FsError> {
        self.state.lock().create_target_at(context, target)
    }

    pub fn write_target(&self, target: &FileTarget, data: &[u8]) -> Result<(), FsError> {
        self.state.lock().write_target(target, data)
    }

    pub fn create_stream(&self, target: &FileTarget) -> Result<OpenStream, FsError> {
        self.state.lock().create_stream(target)
    }

    pub fn write_file(&self, target: &str, data: &[u8]) -> Result<(), FsError> {
        let mut state = self.state.lock();
        let context = state.cwd.clone();
        state.write_file(&context, target, data)
    }

    pub fn write_file_in(
        &self,
        context: &FsContext,
        target: &str,
        data: &[u8],
    ) -> Result<(), FsError> {
        self.state.lock().write_file(context, target, data)
    }

    pub fn delete_file(&self, target: &str) -> Result<(), FsError> {
        let mut state = self.state.lock();
        let context = state.cwd.clone();
        state.delete_file(&context, target)
    }

    pub fn delete_file_in(&self, context: &FsContext, target: &str) -> Result<(), FsError> {
        self.state.lock().delete_file(context, target)
    }

    pub fn delete_dir(&self, target: &str) -> Result<(), FsError> {
        let mut state = self.state.lock();
        let context = state.cwd.clone();
        state.delete_dir(&context, target)
    }

    pub fn delete_dir_in(&self, context: &FsContext, target: &str) -> Result<(), FsError> {
        self.state.lock().delete_dir(context, target)
    }

    pub fn create_dir(&self, target: &str) -> Result<String, FsError> {
        let mut state = self.state.lock();
        let context = state.cwd.clone();
        state.create_dir(&context, target)
    }

    pub fn create_dir_in(&self, context: &FsContext, target: &str) -> Result<String, FsError> {
        self.state.lock().create_dir(context, target)
    }

    pub fn write_recovery_marker(&self) -> Result<(), FsError> {
        let drive = self.state.lock().boot_device().ok_or(FsError::NoBootVolume)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        let fs = FatFs::open(drive.as_ref())?;
        fs.write_file(drive.as_ref(), 0, RECOVERY_MARKER, b"1")
    }

    pub fn take_recovery_marker(&self) -> bool {
        let Some(drive) = self.state.lock().boot_device() else {
            return false;
        };
        if !drive.is_online() {
            return false;
        }
        let Ok(fs) = FatFs::open(drive.as_ref()) else {
            return false;
        };
        let Ok(entry) = fs.lookup(drive.as_ref(), fs.root(), RECOVERY_MARKER) else {
            return false;
        };
        let Ok(mut reader) = fs.open(drive.as_ref(), &entry) else {
            return false;
        };
        let mut marker = [0u8; 1];
        let _ = reader.read(drive.as_ref(), &mut marker);
        let _ = fs.delete_file(drive.as_ref(), 0, RECOVERY_MARKER);
        true
    }

    pub fn write_boot_log(&self, data: &[u8]) -> Result<(), FsError> {
        let (drive, boot_volume) = {
            let state = self.state.lock();
            (state.boot_device(), state.boot_volume)
        };
        let drive = drive.ok_or(FsError::NoBootVolume)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        let fs = FatFs::open(drive.as_ref())?;
        let tail = match boot_volume {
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
        reader.read(drive.as_ref(), buf)
    }
}

impl VfsState {
    fn mount_key(&self, index: usize) -> Option<MountKey> {
        let mount = self.mounts.get(index)?;
        let drive = self.drives.get(mount.drive_idx)?;
        Some(MountKey {
            drive: drive.id(),
            start_lba: mount.part.start_lba,
            number: mount.part.number,
        })
    }

    fn mount_index(&self, key: MountKey) -> Option<usize> {
        (0..self.mounts.len()).find(|index| self.mount_key(*index) == Some(key))
    }

    fn mount_context(&self, index: usize) -> Option<FsContext> {
        let key = self.mount_key(index)?;
        let mount = self.mounts.get(index)?;
        Some(FsContext::new(key, mount.fs.root(), Vec::new()))
    }

    fn current_drive(&self) -> Option<Arc<SharedDevice>> {
        let mount = self.mounts.get(self.mount_index(self.cwd.mount())?)?;
        self.drives.get(mount.drive_idx).cloned()
    }

    fn boot_device(&self) -> Option<Arc<SharedDevice>> {
        let id = self.boot_drive_id?;
        self.drives.iter().find(|drive| drive.id() == id).cloned()
    }

    fn partition_of(&self, key: MountKey) -> Option<PartitionInfo> {
        let index = self.mount_index(key)?;
        self.mounts.get(index).map(|mount| mount.part)
    }

    fn mounted_partition(&self, drive_id: u8, prefer: MountKey) -> Option<PartitionInfo> {
        let index = self.drives.iter().position(|drive| drive.id() == drive_id)?;
        let position = self.preferred_mount(index, prefer)?;
        self.mounts.get(position).map(|mount| mount.part)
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
        let (id, fs) = VfsManager::resolve_boot_drive(&self.drives, self.boot_volume, &mut || {})?;
        let index = self.drives.iter().position(|drive| drive.id() == id)?;
        let parts = self
            .probes
            .get(index)
            .map(|probe| probe.parts.clone())
            .unwrap_or_default();
        let drive = self.drives.get(index)?;
        let part = boot_partition(drive.as_ref(), &parts, &fs);
        self.boot_drive_id = Some(id);
        self.mounts.retain(|mount| mount.drive_idx != index);
        self.mounts.push(Mount {
            drive_idx: index,
            part,
            fs: Box::new(fs),
            writable: true,
        });
        self.cwd = self.mount_context(self.mounts.len() - 1).unwrap_or_default();
        bootlog::log(&format!(
            "VFS: boot volume rebound {} -> {}\n",
            (b'A' + previous.unwrap_or(0) % 26) as char,
            (b'A' + id % 26) as char
        ));
        Some(id)
    }

    fn rebind_current(&mut self) {
        let Some(index) = self.mount_index(self.cwd.mount()) else {
            return;
        };
        let Some(drive_idx) = self.mounts.get(index).map(|mount| mount.drive_idx) else {
            return;
        };
        if self
            .drives
            .get(drive_idx)
            .is_some_and(|drive| drive.is_online())
        {
            return;
        }
        let prefer = self.cwd.mount();
        if self.mount_drive(drive_idx, prefer).is_ok() {
            bootlog::log("VFS: current drive rebound after rescan\n");
        }
    }

    fn preferred_mount(&self, drive_idx: usize, prefer: MountKey) -> Option<usize> {
        if let Some(index) = self.mount_index(prefer) {
            if self
                .mounts
                .get(index)
                .is_some_and(|mount| mount.drive_idx == drive_idx)
            {
                return Some(index);
            }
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

    fn load_mount(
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
        let id = drive.id();
        let started = timer::uptime_ms();
        let fs = {
            let budget = BudgetDevice::new(drive.as_ref(), MOUNT_BUDGET_MS).limited(MOUNT_ACCESS_LIMIT);
            open_partition(&budget, part)?
        };
        let elapsed = timer::uptime_ms().wrapping_sub(started);
        let kind = fs.kind().label();
        let writable = fs.is_writable() && part.kind != PartitionKind::Esp;
        bootlog::log(&format!(
            "VFS: drive {} mounted {}, partition {} at LBA {} in {} ms\n",
            id, kind, part.number, part.start_lba, elapsed
        ));
        self.mounts.push(Mount {
            drive_idx,
            part: *part,
            fs,
            writable,
        });
        Ok(self.mounts.len() - 1)
    }

    fn ensure_mount(&mut self, drive_idx: usize, prefer: MountKey) -> Result<usize, FsError> {
        if let Some(position) = self.preferred_mount(drive_idx, prefer) {
            return Ok(position);
        }
        self.mount_default(drive_idx)
    }

    fn partitions_of(&mut self, drive_idx: usize) -> Result<Vec<PartitionInfo>, FsError> {
        if let Some(probe) = self.probes.get(drive_idx) {
            if probe.stalled() {
                return Err(FsError::Timeout);
            }
            if probe.known() {
                return Ok(probe.parts.clone());
            }
        }
        let probe = {
            let drive = self.drives.get(drive_idx).ok_or(FsError::DriveNotFound)?;
            probe_device(drive.as_ref(), PROBE_BUDGET_MS, &mut || {})
        };
        let parts = probe.parts.clone();
        let stalled = probe.stalled();
        if let Some(slot) = self.probes.get_mut(drive_idx) {
            *slot = probe;
        }
        if stalled {
            Err(FsError::Timeout)
        } else {
            Ok(parts)
        }
    }

    fn mount_default(&mut self, drive_idx: usize) -> Result<usize, FsError> {
        let drive = self.drives.get(drive_idx).ok_or(FsError::DriveNotFound)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        let parts = self.partitions_of(drive_idx)?;
        let part = choose_default(&parts).ok_or(FsError::UnsupportedFs)?;
        self.load_mount(drive_idx, &part)
    }

    fn mount_drive(&mut self, idx: usize, prefer: MountKey) -> Result<(), FsError> {
        let boot = self
            .drives
            .get(idx)
            .is_some_and(|drive| Some(drive.id()) == self.boot_drive_id);
        let reusable = self
            .preferred_mount(idx, prefer)
            .filter(|position| boot || !self.mounts[*position].part.is_system());
        let position = match reusable {
            Some(position) => position,
            None => self.mount_default(idx)?,
        };
        self.select_mount(position);
        Ok(())
    }

    fn mount_partition_key(
        &mut self,
        drive_id: u8,
        number: u32,
        context: &FsContext,
    ) -> Result<FsContext, FsError> {
        let current = context.mount();
        if current.drive == drive_id
            && current.number == number
            && self.mount_index(current).is_some()
        {
            return Ok(context.clone());
        }
        let idx = self.drive_index(drive_id)?;
        if let Some(position) = self
            .mounts
            .iter()
            .position(|mount| mount.drive_idx == idx && mount.part.number == number)
        {
            return self.mount_context(position).ok_or(FsError::NoMount);
        }
        let drive = self.drives.get(idx).ok_or(FsError::DriveNotFound)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        let parts = self.partitions_of(idx)?;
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
        let position = self.load_mount(idx, &part)?;
        self.mount_context(position).ok_or(FsError::NoMount)
    }

    fn set_writable(&mut self, drive_id: u8, writable: bool) -> Result<(), FsError> {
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
        self.cwd = self.mount_context(index).unwrap_or_default();
    }

    fn switch_drive_key(
        &mut self,
        drive_id: u8,
        prefer: MountKey,
    ) -> Result<FsContext, FsError> {
        let idx = self.drive_index(drive_id)?;
        self.mount_drive(idx, prefer)?;
        Ok(self.cwd.clone())
    }

    fn mount_for(&mut self, context: &FsContext, spec: &PathSpec) -> Result<usize, FsError> {
        match spec.drive {
            Some(id) => {
                if context.mount().drive == id {
                    if let Some(index) = self.mount_index(context.mount()) {
                        return Ok(index);
                    }
                }
                let idx = self.drive_index(id)?;
                self.ensure_mount(idx, context.mount())
            }
            None => self.mount_index(context.mount()).ok_or(FsError::NoMount),
        }
    }

    fn mount_writable(&self, mount: usize) -> bool {
        self.mounts
            .get(mount)
            .is_some_and(|mount| mount.writable && mount.fs.is_writable())
    }

    fn resolve_at(
        &self,
        mount: usize,
        context: &FsContext,
        spec: &PathSpec,
    ) -> Result<path::Resolved, FsError> {
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        let mut cwd = entry.fs.root();
        let mut stack: &[(String, NodeId)] = &[];
        if self.mount_key(mount) == Some(context.mount()) {
            cwd = context.dir();
            stack = context.stack();
        }
        path::resolve(entry.fs.as_ref(), drive.as_ref(), cwd, stack, spec)
    }

    fn ensure_dir_at(
        &self,
        mount: usize,
        context: &FsContext,
        spec: &PathSpec,
    ) -> Result<path::Resolved, FsError> {
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        let mut cwd = entry.fs.root();
        let mut stack: &[(String, NodeId)] = &[];
        if self.mount_key(mount) == Some(context.mount()) {
            cwd = context.dir();
            stack = context.stack();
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
        context::format_path(id, stack)
    }

    fn list_dir_at(
        &mut self,
        context: &FsContext,
        target: &str,
    ) -> Result<(String, Vec<FsEntry>), FsError> {
        let spec = path::parse(target);
        let mount = self.mount_for(context, &spec)?;
        let resolved = self.resolve_at(mount, context, &spec)?;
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

    fn change_dir_at(
        &mut self,
        context: &FsContext,
        target: &str,
    ) -> Result<FsContext, FsError> {
        let spec = path::parse(target);
        let mount = self.mount_for(context, &spec)?;
        let resolved = self.resolve_at(mount, context, &spec)?;
        let key = self.mount_key(mount).ok_or(FsError::NoMount)?;
        Ok(FsContext::new(key, resolved.dir, resolved.stack))
    }

    fn open_handle(
        &mut self,
        context: &FsContext,
        target: &str,
    ) -> Result<(FileTarget, OpenFile), FsError> {
        let (mount, found, parent) = self.find_file(context, target)?;
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self
            .drives
            .get(entry.drive_idx)
            .ok_or(FsError::NoDrive)?
            .clone();
        let reader = entry.fs.open(drive.as_ref(), &found)?;
        let key = self.mount_key(mount).ok_or(FsError::NoMount)?;
        let target = FileTarget::new(key, parent, found.name);
        Ok((target, OpenFile { reader, drive }))
    }

    fn find_file(
        &mut self,
        context: &FsContext,
        target: &str,
    ) -> Result<(usize, FsEntry, NodeId), FsError> {
        let spec = path::parse(target);
        if spec.trailing_sep {
            return Err(FsError::NotFound);
        }
        let (parent, name) = path::split_parent(&spec).ok_or(FsError::NotFound)?;
        let mount = self.mount_for(context, &spec)?;
        let resolved = self.resolve_at(mount, context, &parent)?;
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        let found = entry.fs.lookup(drive.as_ref(), resolved.dir, &name)?;
        if found.is_dir {
            return Err(FsError::IsDir);
        }
        Ok((mount, found, resolved.dir))
    }

    fn create_target_at(
        &mut self,
        context: &FsContext,
        target: &str,
    ) -> Result<FileTarget, FsError> {
        let spec = path::parse(target);
        if spec.trailing_sep {
            return Err(FsError::NotFound);
        }
        let (parent, name) = path::split_parent(&spec).ok_or(FsError::NotFound)?;
        let mount = self.mount_for(context, &spec)?;
        if !self.mount_writable(mount) {
            return Err(FsError::ReadOnly);
        }
        let resolved = self.resolve_at(mount, context, &parent)?;
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        let key = self.mount_key(mount).ok_or(FsError::NoMount)?;
        Ok(FileTarget::new(key, resolved.dir, name))
    }

    fn write_target(&mut self, target: &FileTarget, data: &[u8]) -> Result<(), FsError> {
        let mount = self.mount_index(target.mount()).ok_or(FsError::NoMount)?;
        if !self.mount_writable(mount) {
            return Err(FsError::ReadOnly);
        }
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        entry
            .fs
            .write_file(drive.as_ref(), target.dir(), target.name(), data)
    }

    fn create_stream(&self, target: &FileTarget) -> Result<OpenStream, FsError> {
        let mount = self.mount_index(target.mount()).ok_or(FsError::NoMount)?;
        if !self.mount_writable(mount) {
            return Err(FsError::ReadOnly);
        }
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self
            .drives
            .get(entry.drive_idx)
            .ok_or(FsError::NoDrive)?
            .clone();
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        let writer = entry
            .fs
            .create_writer(drive.as_ref(), target.dir(), target.name())?;
        Ok(OpenStream {
            drive,
            writer,
            finished: false,
        })
    }

    fn write_file(
        &mut self,
        context: &FsContext,
        target: &str,
        data: &[u8],
    ) -> Result<(), FsError> {
        let spec = path::parse(target);
        if spec.trailing_sep {
            return Err(FsError::NotFound);
        }
        let (parent, name) = path::split_parent(&spec).ok_or(FsError::NotFound)?;
        let mount = self.mount_for(context, &spec)?;
        if !self.mount_writable(mount) {
            return Err(FsError::ReadOnly);
        }
        let resolved = self.resolve_at(mount, context, &parent)?;
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        entry.fs.write_file(drive.as_ref(), resolved.dir, &name, data)
    }

    fn delete_file(&mut self, context: &FsContext, target: &str) -> Result<(), FsError> {
        let spec = path::parse(target);
        if spec.trailing_sep {
            return Err(FsError::NotFound);
        }
        let (parent, name) = path::split_parent(&spec).ok_or(FsError::NotFound)?;
        let mount = self.mount_for(context, &spec)?;
        if !self.mount_writable(mount) {
            return Err(FsError::ReadOnly);
        }
        let resolved = self.resolve_at(mount, context, &parent)?;
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        entry.fs.delete_file(drive.as_ref(), resolved.dir, &name)
    }

    fn delete_dir(&mut self, context: &FsContext, target: &str) -> Result<(), FsError> {
        let spec = path::parse(target);
        let (parent, name) = path::split_parent(&spec).ok_or(FsError::InvalidName)?;
        let mount = self.mount_for(context, &spec)?;
        if !self.mount_writable(mount) {
            return Err(FsError::ReadOnly);
        }
        let resolved = self.resolve_at(mount, context, &spec)?;
        if self.mount_key(mount) == Some(context.mount()) && resolved.dir == context.dir() {
            return Err(FsError::Busy);
        }
        let parent_resolved = self.resolve_at(mount, context, &parent)?;
        let entry = self.mounts.get(mount).ok_or(FsError::NoMount)?;
        let drive = self.drives.get(entry.drive_idx).ok_or(FsError::NoDrive)?;
        if !drive.is_online() {
            return Err(FsError::DriveOffline);
        }
        entry.fs.delete_dir(drive.as_ref(), parent_resolved.dir, &name)
    }

    fn create_dir(&mut self, context: &FsContext, target: &str) -> Result<String, FsError> {
        let spec = path::parse(target);
        let (parent, name) = path::split_parent(&spec).ok_or(FsError::InvalidName)?;
        let mount = self.mount_for(context, &spec)?;
        if !self.mount_writable(mount) {
            return Err(FsError::ReadOnly);
        }
        let resolved = self.ensure_dir_at(mount, context, &parent)?;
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
}

fn probe_device(device: &dyn BlockDevice, budget_ms: u64, progress: &mut dyn FnMut()) -> DriveProbe {
    let started = timer::uptime_ms();
    bootlog::log(&format!(
        "PART: drive {} probe start, {} ms budget\n",
        device.id(),
        budget_ms
    ));
    progress();
    let budget = BudgetDevice::new(device, budget_ms).limited(PROBE_ACCESS_LIMIT);
    let parts = scan_partitions(&budget);
    progress();
    let mut labels = Vec::with_capacity(parts.len());
    for part in parts.iter() {
        if budget.exhausted() {
            break;
        }
        labels.push(partition_label(&budget, part));
        progress();
    }
    let elapsed = timer::uptime_ms().wrapping_sub(started);
    let stalled = budget.exhausted();
    bootlog::log(&format!(
        "PART: drive {} scan {} ms, {} part(s), reads {}, slow {}, {}\n",
        device.id(),
        elapsed,
        parts.len(),
        budget.reads(),
        budget.slow(),
        if stalled { "stalled" } else { "ok" }
    ));
    progress();
    DriveProbe {
        parts,
        labels,
        state: if stalled {
            ProbeState::Stalled
        } else {
            ProbeState::Ready
        },
    }
}

fn boot_partition(drive: &dyn BlockDevice, parts: &[PartitionInfo], fs: &FatFs) -> PartitionInfo {
    parts
        .iter()
        .find(|part| part.start_lba == fs.part_start_lba)
        .copied()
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
