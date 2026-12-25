use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::Cell;
use core::sync::atomic::{AtomicU32, Ordering};
use crate::kernel::drivers::block_range::{sector_buffer_bytes, valid_lba_range};
use crate::kernel::fs::FsError;
use crate::kernel::utils::sync::{SpinMutex, SpinMutexGuard};
use crate::kernel::utils::{bootlog, timer};

pub const SECTOR_SIZE: usize = 512;

const SLOW_READ_MS: u64 = 250;
const SLOW_READ_LOGS: u32 = 6;
const LOCK_TIMEOUT_MS: u64 = 3000;
const ACCESS_LOGS: u32 = 4;

pub trait BlockDevice {
    fn id(&self) -> u8;
    fn model(&self) -> &str;
    fn sectors(&self) -> u32;
    fn read_sector(&self, lba: u32, buf: &mut [u8]) -> Result<(), FsError>;
    fn write_sector(&self, lba: u32, buf: &[u8]) -> Result<(), FsError>;

    fn is_removable(&self) -> bool {
        false
    }

    fn is_online(&self) -> bool {
        true
    }

    fn size_mb(&self) -> u32 {
        ((self.sectors() as u64 * SECTOR_SIZE as u64) / (1024 * 1024)) as u32
    }

    fn read_sectors(&self, start_lba: u32, count: u32, buf: &mut [u8]) -> Result<(), FsError> {
        let Some(bytes) = sector_buffer_bytes(count, SECTOR_SIZE) else {
            return Err(FsError::BufferTooSmall);
        };
        if buf.len() < bytes {
            return Err(FsError::BufferTooSmall);
        }
        if !valid_lba_range(start_lba, count, self.sectors()) {
            return Err(FsError::ReadError);
        }
        for i in 0..count {
            let offset = i as usize * SECTOR_SIZE;
            self.read_sector(start_lba + i, &mut buf[offset..offset + SECTOR_SIZE])?;
        }
        Ok(())
    }

    fn write_sectors(&self, start_lba: u32, count: u32, buf: &[u8]) -> Result<(), FsError> {
        let Some(bytes) = sector_buffer_bytes(count, SECTOR_SIZE) else {
            return Err(FsError::BufferTooSmall);
        };
        if buf.len() < bytes {
            return Err(FsError::BufferTooSmall);
        }
        if !valid_lba_range(start_lba, count, self.sectors()) {
            return Err(FsError::WriteError);
        }
        for i in 0..count {
            let offset = i as usize * SECTOR_SIZE;
            self.write_sector(start_lba + i, &buf[offset..offset + SECTOR_SIZE])?;
        }
        Ok(())
    }

    fn sync(&self) {}
}

struct DeviceCell(Box<dyn BlockDevice>);

unsafe impl Send for DeviceCell {}

pub struct BudgetDevice<'a> {
    device: &'a dyn BlockDevice,
    deadline: u64,
    max_access: u32,
    reads: Cell<u32>,
    slow: Cell<u32>,
}

impl<'a> BudgetDevice<'a> {
    pub fn new(device: &'a dyn BlockDevice, budget_ms: u64) -> Self {
        Self {
            device,
            deadline: if budget_ms == 0 {
                u64::MAX
            } else {
                timer::deadline_ms(budget_ms)
            },
            max_access: u32::MAX,
            reads: Cell::new(0),
            slow: Cell::new(0),
        }
    }

    pub fn limited(mut self, max_access: u32) -> Self {
        self.max_access = max_access.max(1);
        self
    }

    pub fn exhausted(&self) -> bool {
        timer::timeout_elapsed(self.deadline) || self.reads.get() >= self.max_access
    }

    pub fn reads(&self) -> u32 {
        self.reads.get()
    }

    pub fn slow(&self) -> u32 {
        self.slow.get()
    }

    fn check(&self) -> Result<(), FsError> {
        if self.exhausted() {
            Err(FsError::Timeout)
        } else {
            Ok(())
        }
    }

    fn note(&self, started: u64, lba: u32) {
        self.reads.set(self.reads.get().saturating_add(1));
        let elapsed = timer::uptime_ms().wrapping_sub(started);
        if elapsed < SLOW_READ_MS {
            return;
        }
        let slow = self.slow.get().saturating_add(1);
        self.slow.set(slow);
        if slow <= SLOW_READ_LOGS {
            bootlog::log(&format!(
                "BLOCK: drive {} access LBA {} took {} ms\n",
                self.device.id(),
                lba,
                elapsed
            ));
        }
    }
}

impl BlockDevice for BudgetDevice<'_> {
    fn id(&self) -> u8 {
        self.device.id()
    }

    fn model(&self) -> &str {
        self.device.model()
    }

    fn sectors(&self) -> u32 {
        self.device.sectors()
    }

    fn read_sector(&self, lba: u32, buf: &mut [u8]) -> Result<(), FsError> {
        self.check()?;
        if !valid_lba_range(lba, 1, self.device.sectors()) {
            return Err(FsError::ReadError);
        }
        let started = timer::uptime_ms();
        let result = self.device.read_sector(lba, buf);
        self.note(started, lba);
        result
    }

    fn write_sector(&self, lba: u32, buf: &[u8]) -> Result<(), FsError> {
        self.check()?;
        if !valid_lba_range(lba, 1, self.device.sectors()) {
            return Err(FsError::WriteError);
        }
        let started = timer::uptime_ms();
        let result = self.device.write_sector(lba, buf);
        self.note(started, lba);
        result
    }

    fn is_removable(&self) -> bool {
        self.device.is_removable()
    }

    fn is_online(&self) -> bool {
        self.device.is_online()
    }

    fn size_mb(&self) -> u32 {
        self.device.size_mb()
    }

    fn sync(&self) {
        self.device.sync();
    }
}

pub struct SharedDevice {
    id: u8,
    model: String,
    inner: SpinMutex<DeviceCell>,
    accesses: AtomicU32,
}

impl SharedDevice {
    pub fn new(device: Box<dyn BlockDevice>) -> Arc<Self> {
        Arc::new(Self {
            id: device.id(),
            model: String::from(device.model()),
            inner: SpinMutex::new(DeviceCell(device)),
            accesses: AtomicU32::new(0),
        })
    }

    fn note_access(&self, lba: u32, write: bool) {
        let count = self.accesses.fetch_add(1, Ordering::Relaxed);
        if count >= ACCESS_LOGS {
            return;
        }
        bootlog::log(&format!(
            "BLOCK: drive {} {} LBA {} at {} ms\n",
            self.id,
            if write { "write" } else { "read" },
            lba,
            timer::uptime_ms()
        ));
    }

    fn device(&self) -> Result<SpinMutexGuard<'_, DeviceCell>, FsError> {
        let deadline = timer::deadline_ms(LOCK_TIMEOUT_MS);
        loop {
            if let Some(guard) = self.inner.try_lock() {
                return Ok(guard);
            }
            if timer::timeout_elapsed(deadline) {
                bootlog::log(&format!(
                    "BLOCK: drive {} lock timeout at {} ms\n",
                    self.id,
                    timer::uptime_ms()
                ));
                return Err(FsError::Busy);
            }
            core::hint::spin_loop();
        }
    }
}

impl BlockDevice for SharedDevice {
    fn id(&self) -> u8 {
        self.id
    }

    fn model(&self) -> &str {
        self.model.as_str()
    }

    fn sectors(&self) -> u32 {
        self.device().map(|guard| guard.0.sectors()).unwrap_or(0)
    }

    fn read_sector(&self, lba: u32, buf: &mut [u8]) -> Result<(), FsError> {
        self.note_access(lba, false);
        self.device()?.0.read_sector(lba, buf)
    }

    fn write_sector(&self, lba: u32, buf: &[u8]) -> Result<(), FsError> {
        self.note_access(lba, true);
        self.device()?.0.write_sector(lba, buf)
    }

    fn is_removable(&self) -> bool {
        self.device()
            .map(|guard| guard.0.is_removable())
            .unwrap_or(false)
    }

    fn is_online(&self) -> bool {
        self.device()
            .map(|guard| guard.0.is_online())
            .unwrap_or(false)
    }

    fn size_mb(&self) -> u32 {
        self.device().map(|guard| guard.0.size_mb()).unwrap_or(0)
    }

    fn read_sectors(&self, start_lba: u32, count: u32, buf: &mut [u8]) -> Result<(), FsError> {
        self.note_access(start_lba, false);
        self.device()?.0.read_sectors(start_lba, count, buf)
    }

    fn write_sectors(&self, start_lba: u32, count: u32, buf: &[u8]) -> Result<(), FsError> {
        self.note_access(start_lba, true);
        self.device()?.0.write_sectors(start_lba, count, buf)
    }

    fn sync(&self) {
        if let Ok(guard) = self.device() {
            guard.0.sync();
        }
    }
}

pub fn detect_devices(progress: &mut dyn FnMut()) -> Vec<Box<dyn BlockDevice>> {
    use crate::kernel::utils::bootlog;
    let mut devices: Vec<Box<dyn BlockDevice>> = Vec::new();
    bootlog::log("BLOCK: probing ATA\n");
    progress();
    let ata_drives = crate::kernel::drivers::ata::detect_drives();
    bootlog::log(&format!("BLOCK: ATA -> {} drive(s)\n", ata_drives.len()));
    progress();
    let next_id = ata_drives.len() as u8;
    devices.extend(ata_drives);
    bootlog::log("BLOCK: probing AHCI\n");
    progress();
    let ahci_drives = crate::kernel::drivers::ahci::detect(next_id);
    bootlog::log(&format!("BLOCK: AHCI -> {} drive(s)\n", ahci_drives.len()));
    progress();
    let next_id = next_id + ahci_drives.len() as u8;
    devices.extend(ahci_drives);
    bootlog::log("BLOCK: probing NVMe\n");
    progress();
    let nvme_drives = crate::kernel::drivers::nvme::detect(next_id);
    bootlog::log(&format!("BLOCK: NVMe -> {} drive(s)\n", nvme_drives.len()));
    progress();
    let next_id = next_id + nvme_drives.len() as u8;
    devices.extend(nvme_drives);
    bootlog::log("BLOCK: probing USB storage\n");
    progress();
    let usb_drives = crate::kernel::drivers::usb::msc::detect(next_id);
    bootlog::log(&format!("BLOCK: USB -> {} drive(s)\n", usb_drives.len()));
    progress();
    devices.extend(usb_drives);
    devices
}
