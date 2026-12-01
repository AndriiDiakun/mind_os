use alloc::boxed::Box;
use alloc::vec::Vec;
use crate::kernel::fs::FsError;

pub const SECTOR_SIZE: usize = 512;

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
        if buf.len() < count as usize * SECTOR_SIZE {
            return Err(FsError::BufferTooSmall);
        }
        for i in 0..count {
            let offset = i as usize * SECTOR_SIZE;
            self.read_sector(start_lba + i, &mut buf[offset..offset + SECTOR_SIZE])?;
        }
        Ok(())
    }

    fn write_sectors(&self, start_lba: u32, count: u32, buf: &[u8]) -> Result<(), FsError> {
        if buf.len() < count as usize * SECTOR_SIZE {
            return Err(FsError::BufferTooSmall);
        }
        for i in 0..count {
            let offset = i as usize * SECTOR_SIZE;
            self.write_sector(start_lba + i, &buf[offset..offset + SECTOR_SIZE])?;
        }
        Ok(())
    }
}

pub fn detect_devices() -> Vec<Box<dyn BlockDevice>> {
    let mut devices: Vec<Box<dyn BlockDevice>> = Vec::new();
    let ata_drives = crate::kernel::drivers::ata::detect_drives();
    let next_id = ata_drives.len() as u8;
    devices.extend(ata_drives);
    let ahci_drives = crate::kernel::drivers::ahci::detect(next_id);
    let next_id = next_id + ahci_drives.len() as u8;
    devices.extend(ahci_drives);
    let nvme_drives = crate::kernel::drivers::nvme::detect(next_id);
    let next_id = next_id + nvme_drives.len() as u8;
    devices.extend(nvme_drives);
    devices.extend(crate::kernel::drivers::usb::msc::detect(next_id));
    devices
}
