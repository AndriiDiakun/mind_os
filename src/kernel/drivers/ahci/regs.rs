use core::ptr::{read_volatile, write_volatile};

pub const HBA_GHC: usize = 0x04;
pub const HBA_PI: usize = 0x0C;
pub const HBA_GHC_AE: u32 = 1 << 31;
pub const HBA_GHC_IE: u32 = 1 << 1;
pub const PORT_SIG_SATA: u32 = 0x0000_0101;

pub const PORT_REGS_OFFSET: usize = 0x100;
pub const PORT_STRIDE: usize = 0x80;

pub const PORT_CLB: usize = 0x00;
pub const PORT_CLBU: usize = 0x04;
pub const PORT_FB: usize = 0x08;
pub const PORT_FBU: usize = 0x0C;
pub const PORT_IS: usize = 0x10;
pub const PORT_IE: usize = 0x14;
pub const PORT_IE_DHRE: u32 = 1;
pub const PORT_CMD: usize = 0x18;
pub const PORT_TFD: usize = 0x20;
pub const PORT_SSTS: usize = 0x28;
pub const PORT_SCTL: usize = 0x2C;
pub const PORT_SERR: usize = 0x30;
pub const PORT_SIG: usize = 0x24;
pub const PORT_CI: usize = 0x38;
pub const PORT_CTBA: usize = 0x08;

pub const CMD_HEADER_OPTS_CFL_READ: u32 = 0x05;
pub const CMD_HEADER_PRDTL_SHIFT: u32 = 16;

pub const PORT_CMD_ST: u32 = 1;
pub const PORT_CMD_FRE: u32 = 1 << 4;
pub const PORT_CMD_CR: u32 = 1 << 15;
pub const PORT_CMD_FR: u32 = 1 << 14;
pub const PORT_TFD_ERR: u32 = 1;
pub const PORT_SSTS_DET_NONE: u32 = 0;
pub const PORT_SSTS_DET_PRESENT: u32 = 3;
pub const PORT_SSTS_DET_OFFLINE: u32 = 4;
pub const PORT_SIG_UNASSIGNED: u32 = 0xFFFF_FFFF;

pub const SLOT_COUNT: usize = 32;
pub const COMMAND_LIST_BYTES: usize = SLOT_COUNT * 32;
pub const FIS_RECEIVE_BYTES: usize = 256;
pub const COMMAND_TABLE_BYTES: usize = 0x80 + 0x10;
pub const ALL_PORTS_ALIGNMENT: usize = 1024;

pub const FIS_H2D_REGISTER: u8 = 0x27;
pub const FIS_COMMAND_FLAG: u8 = 0x80;

pub const ATA_CMD_IDENTIFY: u8 = 0xEC;
pub const ATA_CMD_READ_DMA: u8 = 0xC8;
pub const ATA_CMD_WRITE_DMA: u8 = 0xCA;
pub const ATA_CMD_READ_DMA_EXT: u8 = 0x25;
pub const ATA_CMD_WRITE_DMA_EXT: u8 = 0x35;
pub const ATA_CMD_FLUSH_CACHE_EXT: u8 = 0xEA;

pub struct VolatileRegs {
    base: usize,
}

impl VolatileRegs {
    pub const fn new(base: usize) -> Self {
        Self { base }
    }

    #[inline(always)]
    pub fn read(&self, offset: usize) -> u32 {
        unsafe { read_volatile((self.base + offset) as *const u32) }
    }

    #[inline(always)]
    pub fn write(&self, offset: usize, value: u32) {
        unsafe { write_volatile((self.base + offset) as *mut u32, value) }
    }
}

#[repr(C)]
pub struct CommandTable {
    pub fis: [u8; 0x40],
    pub atapi: [u8; 0x10],
    pub reserved: [u8; 0x30],
    pub prdt: [PrdtEntry; 1],
}

impl CommandTable {
    pub unsafe fn program(&mut self, fis: &[u8; 0x40], dba: u64, byte_count: u32) {
        let fis_ptr = self.fis.as_mut_ptr();
        for (i, &byte) in fis.iter().enumerate() {
            write_volatile(fis_ptr.add(i), byte);
        }
        let atapi_ptr = self.atapi.as_mut_ptr();
        for i in 0..self.atapi.len() {
            write_volatile(atapi_ptr.add(i), 0);
        }
        let reserved_ptr = self.reserved.as_mut_ptr();
        for i in 0..self.reserved.len() {
            write_volatile(reserved_ptr.add(i), 0);
        }
        let (low, high) = split_address(dba);
        write_volatile(&mut self.prdt[0].dba, low);
        write_volatile(&mut self.prdt[0].dbau, high);
        write_volatile(&mut self.prdt[0].reserved, 0);
        write_volatile(&mut self.prdt[0].byte_count, byte_count);
    }
}

pub const fn split_address(address: u64) -> (u32, u32) {
    (address as u32, (address >> 32) as u32)
}

#[repr(C)]
pub struct PrdtEntry {
    pub dba: u32,
    pub dbau: u32,
    pub reserved: u32,
    pub byte_count: u32,
}

pub fn build_command_fis(
    command: u8,
    device: u8,
    lba: u64,
    count: u16,
    lba48: bool,
) -> [u8; 0x40] {
    let mut fis = [0u8; 0x40];
    fis[0] = FIS_H2D_REGISTER;
    fis[1] = FIS_COMMAND_FLAG;
    fis[2] = command;
    fis[3] = 0;
    fis[4] = lba as u8;
    fis[5] = (lba >> 8) as u8;
    fis[6] = (lba >> 16) as u8;
    fis[7] = device;
    if lba48 {
        fis[8] = (lba >> 24) as u8;
        fis[9] = (lba >> 32) as u8;
        fis[10] = (lba >> 40) as u8;
    }
    fis[12] = count as u8;
    fis[13] = (count >> 8) as u8;
    fis
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flush_cache_fis_carries_only_the_command() {
        let fis = build_command_fis(ATA_CMD_FLUSH_CACHE_EXT, 0xE0, 0, 0, true);
        assert_eq!(fis[0], FIS_H2D_REGISTER);
        assert_eq!(fis[1], FIS_COMMAND_FLAG);
        assert_eq!(fis[2], ATA_CMD_FLUSH_CACHE_EXT);
        assert_eq!(fis[3], 0);
        assert_eq!(&fis[4..7], &[0, 0, 0]);
        assert_eq!(fis[7], 0xE0);
        assert_eq!(&fis[8..14], &[0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn split_address_keeps_the_high_dword() {
        assert_eq!(split_address(0x1_2345_6789), (0x2345_6789, 1));
        assert_eq!(split_address(0xFFFF_FFFF), (0xFFFF_FFFF, 0));
        assert_eq!(split_address(0x1_0000_0000), (0, 1));
    }

    #[test]
    fn lba28_keeps_high_nibble_in_the_device_register() {
        let fis = build_command_fis(ATA_CMD_READ_DMA, 0xE0 | 0x0A, 0x0ABC_DEF0, 1, false);
        assert_eq!(fis[2], ATA_CMD_READ_DMA);
        assert_eq!(fis[4], 0xF0);
        assert_eq!(fis[5], 0xDE);
        assert_eq!(fis[6], 0xBC);
        assert_eq!(fis[7], 0xEA);
        assert_eq!(fis[8], 0);
        assert_eq!(fis[9], 0);
        assert_eq!(fis[10], 0);
        assert_eq!(fis[12], 1);
        assert_eq!(fis[13], 0);
    }

    #[test]
    fn lba48_splits_the_whole_address() {
        let fis = build_command_fis(ATA_CMD_READ_DMA_EXT, 0xE0, 0x0012_3456_7890, 0x0102, true);
        assert_eq!(fis[2], ATA_CMD_READ_DMA_EXT);
        assert_eq!(fis[4], 0x90);
        assert_eq!(fis[5], 0x78);
        assert_eq!(fis[6], 0x56);
        assert_eq!(fis[7], 0xE0);
        assert_eq!(fis[8], 0x34);
        assert_eq!(fis[9], 0x12);
        assert_eq!(fis[10], 0x00);
        assert_eq!(fis[12], 0x02);
        assert_eq!(fis[13], 0x01);
    }
}
