use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use crate::kernel::drivers::ata_identify;
use crate::kernel::drivers::block::{BlockDevice, SECTOR_SIZE};
use crate::kernel::drivers::block_range::{sector_buffer_bytes, valid_lba_range};
use crate::kernel::fs::FsError;
use crate::kernel::utils::port::{inb, inw, outb, outw};
use crate::kernel::utils::timer;

pub struct AtaDrive {
    pub id: u8,
    pub base_port: u16,
    pub is_slave: bool,
    model: String,
    sectors_total: u32,
    lba48: bool,
}

const PIO_READY_SPINS: u32 = 5_000_000;
const PIO_DATA_TIMEOUT_MS: u64 = 2_000;
const PIO_IDLE_TIMEOUT_MS: u64 = 5_000;
const MAX_PIO_SECTORS: u32 = 255;
const CMD_READ_SECTORS: u8 = 0x20;
const CMD_WRITE_SECTORS: u8 = 0x30;
const CMD_READ_SECTORS_EXT: u8 = 0x24;
const CMD_WRITE_SECTORS_EXT: u8 = 0x34;
const CMD_FLUSH_CACHE: u8 = 0xE7;
const CMD_IDENTIFY: u8 = 0xEC;
const STATUS_BSY: u8 = 0x80;
const STATUS_DRQ: u8 = 0x08;
const STATUS_ERR: u8 = 0x01;
const STATUS_DF: u8 = 0x20;

impl BlockDevice for AtaDrive {
    fn id(&self) -> u8 {
        self.id
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn sectors(&self) -> u32 {
        self.sectors_total
    }

    fn read_sector(&self, lba: u32, buffer: &mut [u8]) -> Result<(), FsError> {
        self.read_sectors(lba, 1, buffer)
    }

    fn write_sector(&self, lba: u32, buffer: &[u8]) -> Result<(), FsError> {
        self.write_sectors(lba, 1, buffer)
    }

    fn read_sectors(&self, start_lba: u32, count: u32, buf: &mut [u8]) -> Result<(), FsError> {
        if count == 0 {
            return Ok(());
        }
        let Some(bytes) = sector_buffer_bytes(count, SECTOR_SIZE) else {
            return Err(FsError::BufferTooSmall);
        };
        if buf.len() < bytes {
            return Err(FsError::BufferTooSmall);
        }
        if !valid_lba_range(start_lba, count, self.sectors_total) {
            return Err(FsError::ReadError);
        }
        let mut done = 0u32;
        while done < count {
            let run = (count - done).min(MAX_PIO_SECTORS);
            self.issue(false, (start_lba + done) as u64, run as u8);
            for sector in 0..run {
                self.wait_data_ready()?;
                let offset = (done + sector) as usize * SECTOR_SIZE;
                unsafe {
                    for word_index in 0..256 {
                        let word = inw(self.base_port);
                        buf[offset + word_index * 2] = word as u8;
                        buf[offset + word_index * 2 + 1] = (word >> 8) as u8;
                    }
                }
            }
            done += run;
        }
        self.wait_engine_idle()
    }

    fn write_sectors(&self, start_lba: u32, count: u32, buf: &[u8]) -> Result<(), FsError> {
        if count == 0 {
            return Ok(());
        }
        let Some(bytes) = sector_buffer_bytes(count, SECTOR_SIZE) else {
            return Err(FsError::BufferTooSmall);
        };
        if buf.len() < bytes {
            return Err(FsError::BufferTooSmall);
        }
        if !valid_lba_range(start_lba, count, self.sectors_total) {
            return Err(FsError::WriteError);
        }
        let mut done = 0u32;
        while done < count {
            let run = (count - done).min(MAX_PIO_SECTORS);
            self.issue(true, (start_lba + done) as u64, run as u8);
            for sector in 0..run {
                self.wait_data_ready()?;
                let offset = (done + sector) as usize * SECTOR_SIZE;
                unsafe {
                    for word_index in 0..256 {
                        outw(
                            self.base_port,
                            u16::from_le_bytes([
                                buf[offset + word_index * 2],
                                buf[offset + word_index * 2 + 1],
                            ]),
                        );
                    }
                }
            }
            done += run;
        }
        self.wait_engine_idle()?;
        unsafe {
            outb(self.base_port + 7, CMD_FLUSH_CACHE);
        }
        self.wait_engine_idle()
    }
}

impl AtaDrive {
    fn issue(&self, write: bool, lba: u64, count: u8) {
        unsafe {
            let select = 0xE0 | ((self.is_slave as u8) << 4);
            if self.lba48 {
                let command = if write {
                    CMD_WRITE_SECTORS_EXT
                } else {
                    CMD_READ_SECTORS_EXT
                };
                outb(self.base_port + 6, select);
                for _ in 0..4 {
                    let _ = inb(self.base_port + 7);
                }
                outb(self.base_port + 2, 0);
                outb(self.base_port + 3, (lba >> 24) as u8);
                outb(self.base_port + 4, (lba >> 32) as u8);
                outb(self.base_port + 5, (lba >> 40) as u8);
                outb(self.base_port + 2, count);
                outb(self.base_port + 3, lba as u8);
                outb(self.base_port + 4, (lba >> 8) as u8);
                outb(self.base_port + 5, (lba >> 16) as u8);
                outb(self.base_port + 7, command);
            } else {
                let command = if write {
                    CMD_WRITE_SECTORS
                } else {
                    CMD_READ_SECTORS
                };
                let drive_sel = select | (((lba >> 24) & 0x0F) as u8);
                outb(self.base_port + 6, drive_sel);
                for _ in 0..4 {
                    let _ = inb(self.base_port + 7);
                }
                outb(self.base_port + 2, count);
                outb(self.base_port + 3, lba as u8);
                outb(self.base_port + 4, (lba >> 8) as u8);
                outb(self.base_port + 5, (lba >> 16) as u8);
                outb(self.base_port + 7, command);
            }
        }
    }

    fn wait_data_ready(&self) -> Result<(), FsError> {
        match self.wait_pio(true, PIO_DATA_TIMEOUT_MS)? {
            true => Ok(()),
            false => Err(FsError::ReadError),
        }
    }

    fn wait_engine_idle(&self) -> Result<(), FsError> {
        match self.wait_pio(false, PIO_IDLE_TIMEOUT_MS)? {
            true => Ok(()),
            false => Err(FsError::WriteError),
        }
    }

    fn wait_pio(&self, require_drq: bool, timeout_ms: u64) -> Result<bool, FsError> {
        let ticking = timer::is_ticking();
        let deadline = timer::deadline_ms(timeout_ms);
        let mut spins = 0u32;
        loop {
            let status = unsafe { inb(self.base_port + 7) };
            if status & STATUS_BSY == 0 {
                if require_drq && status & STATUS_DRQ != 0 {
                    return Ok(true);
                }
                if status & (STATUS_ERR | STATUS_DF) != 0 {
                    return Ok(false);
                }
                if !require_drq {
                    return Ok(true);
                }
            }
            if ticking {
                if timer::timeout_elapsed(deadline) {
                    return Err(FsError::Timeout);
                }
            } else {
                spins = spins.saturating_add(1);
                if spins >= PIO_READY_SPINS {
                    return Err(FsError::Timeout);
                }
            }
            core::hint::spin_loop();
        }
    }
}

pub fn detect_drives() -> Vec<Box<dyn BlockDevice>> {
    let mut drives: Vec<Box<dyn BlockDevice>> = Vec::new();
    let targets = [(0x1F0, false, 0), (0x1F0, true, 1), (0x170, false, 2), (0x170, true, 3)];

    for &(base_port, is_slave, id) in &targets {
        if let Some(drive) = identify_drive(base_port, is_slave, id) {
            drives.push(Box::new(drive));
        }
    }
    drives
}

fn identify_drive(base_port: u16, is_slave: bool, id: u8) -> Option<AtaDrive> {
    unsafe {
        outb(base_port + 6, if is_slave { 0xB0 } else { 0xA0 });
        for _ in 0..4 {
            let _ = inb(base_port + 7);
        }

        outb(base_port + 2, 0);
        outb(base_port + 3, 0);
        outb(base_port + 4, 0);
        outb(base_port + 5, 0);
        outb(base_port + 7, CMD_IDENTIFY);

        let status = inb(base_port + 7);
        if status == 0 || status == 0xFF {
            return None;
        }

        let mut ready = false;
        for _ in 0..100_000 {
            let s = inb(base_port + 7);
            if (s & 0x80) == 0 {
                if inb(base_port + 4) != 0 || inb(base_port + 5) != 0 {
                    return None;
                }
                if (s & 0x08) != 0 {
                    ready = true;
                    break;
                }
            }
            core::hint::spin_loop();
        }

        if !ready {
            return None;
        }

        let mut words = [0u16; 256];
        for word in words.iter_mut() {
            *word = inw(base_port);
        }

        let info = ata_identify::parse(&words)?;
        Some(AtaDrive {
            id,
            base_port,
            is_slave,
            model: if info.model.is_empty() {
                String::from("Generic Drive")
            } else {
                info.model
            },
            sectors_total: info.sectors,
            lba48: info.lba48,
        })
    }
}
