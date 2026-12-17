use alloc::string::String;
use core::ptr::{read_volatile, write_volatile};

pub const CAP: usize = 0x00;
pub const CC: usize = 0x14;
pub const CSTS: usize = 0x1C;
pub const AQA: usize = 0x24;
pub const ASQ: usize = 0x28;
pub const ACQ: usize = 0x30;

pub const CAP_MQES_MASK: u64 = 0xFFFF;
pub const CAP_DSTRD_SHIFT: u64 = 32;
pub const CAP_DSTRD_MASK: u64 = 0xF;

pub const CC_EN: u32 = 1;
pub const CC_IOSQES: u32 = 6 << 16;
pub const CC_IOCQES: u32 = 4 << 20;
pub const CSTS_RDY: u32 = 1;

pub const QUEUE_DBL_REGION: usize = 0x1000;

pub const ADMIN_QUEUE_ENTRIES: u32 = 8;
pub const IO_QUEUE_ENTRIES: u32 = 16;
pub const QUEUE_ENTRY_SQ_BYTES: usize = 64;
pub const QUEUE_ENTRY_CQ_BYTES: usize = 16;
pub const IDENTIFY_DATA_BYTES: usize = 4096;

pub const OP_CREATE_IO_SQ: u8 = 0x01;
pub const OP_CREATE_IO_CQ: u8 = 0x05;
pub const OP_IDENTIFY: u8 = 0x06;
pub const OP_FLUSH: u8 = 0x00;
pub const OP_IO_READ: u8 = 0x02;
pub const OP_IO_WRITE: u8 = 0x01;

pub const CNS_CONTROLLER: u32 = 1;
pub const CNS_NAMESPACE: u32 = 0;
pub const NSID_FIRST: u32 = 1;

pub const STATUS_SUCCESS: u32 = 0;

pub struct NvmeRegs {
    base: usize,
}

impl NvmeRegs {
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

    #[inline(always)]
    pub fn read64(&self, offset: usize) -> u64 {
        let low = self.read(offset) as u64;
        let high = self.read(offset + 4) as u64;
        low | (high << 32)
    }

    #[inline(always)]
    pub fn write64(&self, offset: usize, value: u64) {
        self.write(offset, value as u32);
        self.write(offset + 4, (value >> 32) as u32);
    }

    pub fn doorbell_offset(&self, queue_id: u32, completion: bool, stride: usize) -> usize {
        let slot = 2 * queue_id as usize + completion as usize;
        QUEUE_DBL_REGION + slot * stride
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SubmissionEntry(pub [u32; 16]);

impl SubmissionEntry {
    pub const fn zeroed() -> Self {
        Self([0; 16])
    }

    fn base(&mut self, opc: u8, cid: u16, nsid: u32, prp1: u64) {
        self.0[0] = (cid as u32) << 16 | opc as u32;
        self.0[1] = nsid;
        self.0[6] = prp1 as u32;
        self.0[7] = (prp1 >> 32) as u32;
    }

    pub fn identify(&mut self, cid: u16, nsid: u32, cns: u32, prp1: u64) {
        self.base(OP_IDENTIFY, cid, nsid, prp1);
        self.0[10] = cns;
    }

    pub fn create_io_cq(&mut self, cid: u16, cqid: u32, qsize: u32, prp1: u64) {
        self.base(OP_CREATE_IO_CQ, cid, 0, prp1);
        self.0[10] = cqid | (qsize - 1) << 16;
        self.0[11] = 1;
    }

    pub fn create_io_sq(&mut self, cid: u16, sqid: u32, qsize: u32, cqid: u32, prp1: u64) {
        self.base(OP_CREATE_IO_SQ, cid, 0, prp1);
        self.0[10] = sqid | (qsize - 1) << 16;
        self.0[11] = 1 | cqid << 16;
    }

    pub fn io(
        &mut self,
        opc: u8,
        cid: u16,
        nsid: u32,
        lba: u64,
        blocks: u16,
        prp1: u64,
        prp2: u64,
    ) {
        self.base(opc, cid, nsid, prp1);
        self.0[8] = prp2 as u32;
        self.0[9] = (prp2 >> 32) as u32;
        self.0[10] = lba as u32;
        self.0[11] = (lba >> 32) as u32;
        self.0[12] = (blocks - 1) as u32;
    }

    pub fn flush(&mut self, cid: u16, nsid: u32) {
        self.base(OP_FLUSH, cid, nsid, 0);
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CompletionEntry(pub [u32; 4]);

impl CompletionEntry {
    pub fn phase(&self) -> u8 {
        ((self.0[3] >> 16) & 1) as u8
    }

    pub fn status(&self) -> u32 {
        (self.0[3] >> 17) & 0x7FFF
    }

    pub fn cid(&self) -> u16 {
        self.0[3] as u16
    }
}

pub fn parse_ascii_field(data: &[u8], offset: usize, len: usize) -> String {
    let end = (offset + len).min(data.len());
    let raw = core::str::from_utf8(&data[offset..end]).unwrap_or("");
    let trimmed = raw.trim_matches(' ');
    String::from(trimmed)
}
