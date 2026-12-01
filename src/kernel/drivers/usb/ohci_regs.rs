pub const REG_REVISION: usize = 0x00;
pub const REG_CONTROL: usize = 0x04;
pub const REG_COMMAND: usize = 0x08;
pub const REG_INTERRUPT_STATUS: usize = 0x0c;
pub const REG_INTERRUPT_DISABLE: usize = 0x14;
pub const REG_HCCA: usize = 0x18;
pub const REG_CONTROL_HEAD_ED: usize = 0x20;
pub const REG_BULK_HEAD_ED: usize = 0x28;
pub const REG_FM_INTERVAL: usize = 0x34;
pub const REG_PERIODIC_START: usize = 0x40;
pub const REG_LS_THRESHOLD: usize = 0x44;
pub const REG_RH_DESCRIPTOR_A: usize = 0x48;
pub const REG_RH_DESCRIPTOR_B: usize = 0x4c;
pub const REG_RH_STATUS: usize = 0x50;
pub const REG_RH_PORT_BASE: usize = 0x54;

pub const CONTROL_CBSR: u32 = 0x0000_0003;
pub const CONTROL_PLE: u32 = 1 << 2;
pub const CONTROL_CLE: u32 = 1 << 4;
pub const CONTROL_BLE: u32 = 1 << 5;
pub const CONTROL_HCFS_OPERATIONAL: u32 = 2 << 6;
pub const CONTROL_HCFS_MASK: u32 = 3 << 6;

pub const COMMAND_HCR: u32 = 1 << 0;
pub const COMMAND_CLF: u32 = 1 << 1;
pub const COMMAND_BLF: u32 = 1 << 2;

pub const INTERRUPT_WDH: u32 = 1 << 1;
pub const INTERRUPT_ALL: u32 = 0xffff_ffff;

pub const RH_A_NDP_MASK: u32 = 0x0000_00ff;
pub const RH_A_PSM: u32 = 1 << 8;
pub const RH_A_NPS: u32 = 1 << 9;
pub const RH_A_POTPGT_SHIFT: u32 = 24;

pub const RH_HS_LPSC: u32 = 1 << 16;

pub const RH_PS_CCS: u32 = 1 << 0;
pub const RH_PS_PES: u32 = 1 << 1;
pub const RH_PS_PRS: u32 = 1 << 4;
pub const RH_PS_PPS: u32 = 1 << 8;
pub const RH_PS_LSDA: u32 = 1 << 9;
pub const RH_PS_CSC: u32 = 1 << 16;
pub const RH_PS_PESC: u32 = 1 << 17;
pub const RH_PS_PSSC: u32 = 1 << 18;
pub const RH_PS_PRSC: u32 = 1 << 20;
pub const RH_PS_CLEAR_CHANGES: u32 = RH_PS_CSC | RH_PS_PESC | RH_PS_PSSC | RH_PS_PRSC;

pub const FRAME_INTERVAL: u32 = 0x2edf;
pub const FRAME_LARGEST_DATA_PACKET: u32 = 0x2778;
pub const FM_INTERVAL: u32 = (FRAME_LARGEST_DATA_PACKET << 16) | FRAME_INTERVAL;
pub const PERIODIC_START: u32 = 0x2a2f;
pub const LS_THRESHOLD: u32 = 0x0628;

pub const HCCA_INTERRUPT_TABLE: usize = 0;
pub const HCCA_DONE_HEAD: usize = 132;

pub const ED_INFO: usize = 0;
pub const ED_TAIL: usize = 4;
pub const ED_HEAD: usize = 8;
pub const ED_NEXT: usize = 12;
pub const ED_SIZE: usize = 16;

pub const TD_INFO: usize = 0;
pub const TD_CURRENT_BUFFER: usize = 4;
pub const TD_NEXT: usize = 8;
pub const TD_BUFFER_END: usize = 12;
pub const TD_SIZE: usize = 16;
