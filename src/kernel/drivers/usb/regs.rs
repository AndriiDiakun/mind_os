use core::ptr::{read_volatile, write_volatile};

pub const CAP_HC_S_PARAMS: usize = 0x04;
pub const CAP_HC_C_PARAMS: usize = 0x08;

pub const HC_S_PARAMS_PORTS_MASK: u32 = 0x0f;
pub const HC_S_PARAMS_PPC: u32 = 1 << 4;
pub const HC_S_PARAMS_N_CC_SHIFT: u32 = 12;
pub const HC_S_PARAMS_N_CC_MASK: u32 = 0x0f;
pub const HC_C_PARAMS_EECP_MASK: u32 = 0xff00;
pub const HC_C_PARAMS_EECP_SHIFT: u32 = 8;
pub const HC_C_PARAMS_64BIT: u32 = 1 << 0;

pub const USBCMD: usize = 0x00;
pub const USBSTS: usize = 0x04;
pub const USBINTR: usize = 0x08;
pub const FRINDEX: usize = 0x0C;
pub const CTRL_DS_SEGMENT: usize = 0x10;
pub const PERIODIC_LIST_BASE: usize = 0x14;
pub const ASYNC_LIST_ADDR: usize = 0x18;
pub const CONFIG_FLAG: usize = 0x40;
pub const PORT_SC_BASE: usize = 0x44;

pub const USBCMD_RUN: u32 = 1 << 0;
pub const USBCMD_HCRST: u32 = 1 << 1;
pub const USBCMD_PSE: u32 = 1 << 4;
pub const USBCMD_ASE: u32 = 1 << 5;

pub const USBSTS_USBINT: u32 = 1 << 0;
pub const USBSTS_USBERRINT: u32 = 1 << 1;
pub const USBSTS_PCD: u32 = 1 << 2;
pub const USBSTS_FLR: u32 = 1 << 3;
pub const USBSTS_HSE: u32 = 1 << 4;
pub const USBSTS_IAA: u32 = 1 << 5;
pub const USBSTS_HALT: u32 = 1 << 12;
pub const USBSTS_PS: u32 = 1 << 14;
pub const USBSTS_ASS: u32 = 1 << 15;

pub const USBSTS_CLEAR: u32 = USBSTS_USBINT
    | USBSTS_USBERRINT
    | USBSTS_PCD
    | USBSTS_FLR
    | USBSTS_HSE
    | USBSTS_IAA;

pub const PORT_SC_CONNECT: u32 = 1 << 0;
pub const PORT_SC_CSC: u32 = 1 << 1;
pub const PORT_SC_PED: u32 = 1 << 2;
pub const PORT_SC_PRESET: u32 = 1 << 8;
pub const PORT_SC_LINE_K: u32 = 0x1 << 10;
pub const PORT_SC_LINE_J: u32 = 0x2 << 10;
pub const PORT_SC_PPOWER: u32 = 1 << 12;
pub const PORT_SC_POWNER: u32 = 1 << 13;

pub const EOC_ID_LEGACY: u8 = 1;
pub const LEGSUP_BIOS_OWNED: u32 = 1 << 16;
pub const LEGSUP_OS_OWNED: u32 = 1 << 24;
pub const LEGSUP_ID_MASK: u32 = 0xff;

pub const UHCI_USBCMD: u16 = 0x00;
pub const UHCI_USBSTS: u16 = 0x02;
pub const UHCI_USBINTR: u16 = 0x04;
pub const UHCI_USBFRNUM: u16 = 0x06;
pub const UHCI_USBFLBASEADD: u16 = 0x08;
pub const UHCI_SOFMOD: u16 = 0x0c;
pub const UHCI_USBPORTSC1: u16 = 0x10;

pub const UHCI_CMD_RS: u16 = 1 << 0;
pub const UHCI_CMD_HCRESET: u16 = 1 << 1;
pub const UHCI_CMD_CF: u16 = 1 << 6;
pub const UHCI_CMD_MAXP: u16 = 1 << 7;

pub const UHCI_STS_HCHALTED: u16 = 1 << 5;

pub const UHCI_PORT_CCS: u16 = 1 << 0;
pub const UHCI_PORT_CSC: u16 = 1 << 1;
pub const UHCI_PORT_EN: u16 = 1 << 2;
pub const UHCI_PORT_ENC: u16 = 1 << 3;
pub const UHCI_PORT_LSDA: u16 = 1 << 8;
pub const UHCI_PORT_RESET: u16 = 1 << 9;

pub const UHCI_PORTS: usize = 2;

pub const UHCI_TD_CRC_TIMEOUT: u32 = 1 << 18;
pub const UHCI_TD_NAK: u32 = 1 << 19;
pub const UHCI_TD_BABBLE: u32 = 1 << 20;
pub const UHCI_TD_BUF_ERR: u32 = 1 << 21;
pub const UHCI_TD_STALL: u32 = 1 << 22;
pub const UHCI_TD_ACTIVE: u32 = 1 << 23;
pub const UHCI_TD_LS: u32 = 1 << 26;
pub const UHCI_TD_CERR: u32 = 3 << 27;

pub const UHCI_LINK_TERMINATE: u32 = 1;
pub const UHCI_LINK_QH: u32 = 1 << 1;
pub const UHCI_LINK_DEPTH_FIRST: u32 = 1 << 2;

pub const UHCI_PID_SETUP: u32 = 0x2d;
pub const UHCI_PID_IN: u32 = 0x69;
pub const UHCI_PID_OUT: u32 = 0xe1;

pub const XHCI_CAP_HCSPARAMS1: usize = 0x04;
pub const XHCI_CAP_HCSPARAMS2: usize = 0x08;
pub const XHCI_CAP_HCCPARAMS1: usize = 0x10;
pub const XHCI_CAP_DBOFF: usize = 0x14;
pub const XHCI_CAP_RTSOFF: usize = 0x18;

pub const XHCI_MAX_SLOTS_MASK: u32 = 0xff;
pub const XHCI_MAX_PORTS_SHIFT: u32 = 24;
pub const XHCI_MAX_PORTS_MASK: u32 = 0xff;
pub const XHCI_SCRATCHPAD_SHIFT: u32 = 21;
pub const XHCI_SCRATCHPAD_MASK: u32 = 0x1f;
pub const XHCI_CSZ: u32 = 1 << 2;
pub const XHCI_XECP_SHIFT: u32 = 16;
pub const XHCI_XECP_MASK: u32 = 0xffff;

pub const XHCI_ECP_ID_LEGACY: u8 = 1;
pub const XHCI_ECP_ID_SUPPORTED_PROTOCOL: u8 = 2;
pub const XHCI_LEGACY_BIOS_OWNED: u32 = 1 << 16;
pub const XHCI_LEGACY_OS_OWNED: u32 = 1 << 24;

pub const XHCI_ECP_REVISION_MAJOR_SHIFT: u32 = 24;
pub const XHCI_ECP_NEXT_MASK: u32 = 0xff;
pub const XHCI_ECP_NEXT_SHIFT: u32 = 8;
pub const XHCI_PROTOCOL_PORT_OFFSET_MASK: u32 = 0xff;
pub const XHCI_PROTOCOL_PORT_COUNT_SHIFT: u32 = 8;
pub const XHCI_PROTOCOL_PORT_COUNT_MASK: u32 = 0xff;
pub const XHCI_PROTOCOL_PSI_COUNT_SHIFT: u32 = 28;
pub const XHCI_PROTOCOL_PSI_COUNT_MASK: u32 = 0x0f;
pub const XHCI_PROTOCOL_REVISION_USB2: u8 = 2;
pub const XHCI_PROTOCOL_REVISION_USB3: u8 = 3;
pub const XHCI_PROTOCOL_WORDS: usize = 2;

pub const XHCI_OP_USBCMD: usize = 0x00;
pub const XHCI_OP_USBSTS: usize = 0x04;
pub const XHCI_OP_CRCR: usize = 0x18;
pub const XHCI_OP_DCBAAP: usize = 0x30;
pub const XHCI_OP_CONFIG: usize = 0x38;
pub const XHCI_OP_PORTSC: usize = 0x400;

pub const XHCI_CMD_RUN: u32 = 1 << 0;
pub const XHCI_CMD_RESET: u32 = 1 << 1;
pub const XHCI_CONFIG_SLOTS_MASK: u32 = 0xff;

pub const XHCI_STS_HALTED: u32 = 1 << 0;
pub const XHCI_STS_HSE: u32 = 1 << 1;
pub const XHCI_STS_EINT: u32 = 1 << 2;
pub const XHCI_STS_PCD: u32 = 1 << 3;
pub const XHCI_STS_SSS: u32 = 1 << 4;
pub const XHCI_STS_NOT_READY: u32 = 1 << 11;
pub const XHCI_STS_CLEAR: u32 = XHCI_STS_HSE | XHCI_STS_EINT | XHCI_STS_PCD | XHCI_STS_SSS;

pub const XHCI_CRCR_RCS: u32 = 1 << 0;

pub const XHCI_PORT_CCS: u32 = 1 << 0;
pub const XHCI_PORT_PED: u32 = 1 << 1;
pub const XHCI_PORT_OCA: u32 = 1 << 3;
pub const XHCI_PORT_PR: u32 = 1 << 4;
pub const XHCI_PORT_PLS_SHIFT: u32 = 5;
pub const XHCI_PORT_PLS_MASK: u32 = 0x0f;
pub const XHCI_PORT_PP: u32 = 1 << 9;
pub const XHCI_PORT_SPEED_SHIFT: u32 = 10;
pub const XHCI_PORT_SPEED_MASK: u32 = 0x0f;
pub const XHCI_PORT_LWS: u32 = 1 << 16;
pub const XHCI_PORT_CSC: u32 = 1 << 17;
pub const XHCI_PORT_PEC: u32 = 1 << 18;
pub const XHCI_PORT_WRC: u32 = 1 << 19;
pub const XHCI_PORT_OCC: u32 = 1 << 20;
pub const XHCI_PORT_PRC: u32 = 1 << 21;
pub const XHCI_PORT_PLC: u32 = 1 << 22;
pub const XHCI_PORT_CEC: u32 = 1 << 23;

pub const XHCI_PORT_PLS_U0: u32 = 0;
pub const XHCI_PORT_PLS_U3: u32 = 3;
pub const XHCI_PORT_PLS_HOT_RESET: u32 = 9;
pub const XHCI_PORT_PLS_RESUME: u32 = 15;

pub const XHCI_PORT_RO_MASK: u32 = (1 << 0) | (1 << 3) | (0xf << 10) | (1 << 30);
pub const XHCI_PORT_RWS_MASK: u32 = (0xf << 5) | (1 << 9) | (0x3 << 14) | (0x7 << 25);

pub const XHCI_PORT_CHANGES: u32 = XHCI_PORT_CSC
    | XHCI_PORT_PEC
    | XHCI_PORT_WRC
    | XHCI_PORT_OCC
    | XHCI_PORT_PRC
    | XHCI_PORT_PLC
    | XHCI_PORT_CEC;

pub const XHCI_RT_IMAN: usize = 0x20;
pub const XHCI_RT_IMOD: usize = 0x24;
pub const XHCI_RT_ERSTSZ: usize = 0x28;
pub const XHCI_RT_ERSTBA: usize = 0x30;
pub const XHCI_RT_ERDP: usize = 0x38;

pub const XHCI_ERDP_EHB: u32 = 1 << 3;

pub struct XhciRegs {
    cap_base: usize,
    op_base: usize,
    runtime_base: usize,
    doorbell_base: usize,
}

impl XhciRegs {
    pub fn new(mmio: usize) -> Self {
        let cap_length = unsafe { read_volatile(mmio as *const u8) } as usize;
        let dboff = unsafe { read_volatile((mmio + XHCI_CAP_DBOFF) as *const u32) } & !0x3;
        let rtsoff = unsafe { read_volatile((mmio + XHCI_CAP_RTSOFF) as *const u32) } & !0x1f;
        Self {
            cap_base: mmio,
            op_base: mmio + cap_length,
            runtime_base: mmio + rtsoff as usize,
            doorbell_base: mmio + dboff as usize,
        }
    }

    pub fn read_cap32(&self, offset: usize) -> u32 {
        unsafe { read_volatile((self.cap_base + offset) as *const u32) }
    }

    pub fn write_cap32(&self, offset: usize, value: u32) {
        unsafe { write_volatile((self.cap_base + offset) as *mut u32, value) }
    }

    pub fn read_op32(&self, offset: usize) -> u32 {
        unsafe { read_volatile((self.op_base + offset) as *const u32) }
    }

    pub fn write_op32(&self, offset: usize, value: u32) {
        unsafe { write_volatile((self.op_base + offset) as *mut u32, value) }
    }

    pub fn set_op32(&self, offset: usize, mask: u32) {
        self.write_op32(offset, self.read_op32(offset) | mask);
    }

    pub fn clear_op32(&self, offset: usize, mask: u32) {
        self.write_op32(offset, self.read_op32(offset) & !mask);
    }

    pub fn write_rt32(&self, offset: usize, value: u32) {
        unsafe { write_volatile((self.runtime_base + offset) as *mut u32, value) }
    }

    pub fn write_op64(&self, offset: usize, value: u64) {
        self.write_op32(offset, value as u32);
        self.write_op32(offset + 4, (value >> 32) as u32);
    }

    pub fn read_op64(&self, offset: usize) -> u64 {
        self.read_op32(offset) as u64 | ((self.read_op32(offset + 4) as u64) << 32)
    }

    pub fn write_rt64(&self, offset: usize, value: u64) {
        self.write_rt32(offset, value as u32);
        self.write_rt32(offset + 4, (value >> 32) as u32);
    }

    pub fn ring_doorbell(&self, slot: u8, value: u32) {
        unsafe {
            write_volatile(
                (self.doorbell_base + slot as usize * 4) as *mut u32,
                value,
            )
        }
    }

    pub fn read_port32(&self, port: usize) -> u32 {
        self.read_op32(XHCI_OP_PORTSC + port * 0x10)
    }

    pub fn write_port32(&self, port: usize, value: u32) {
        self.write_op32(XHCI_OP_PORTSC + port * 0x10, value);
    }

    pub fn write_port_pmsc(&self, port: usize, value: u32) {
        self.write_op32(XHCI_OP_PORTSC + port * 0x10 + 4, value);
    }
}

pub struct EhciRegs {
    cap_base: usize,
    op_base: usize,
}

impl EhciRegs {
    pub fn new(mmio: usize) -> Self {
        let cap_length = unsafe { read_volatile(mmio as *const u8) } as usize;
        Self {
            cap_base: mmio,
            op_base: mmio + cap_length,
        }
    }

    pub fn read32(&self, offset: usize) -> u32 {
        unsafe { read_volatile((self.cap_base + offset) as *const u32) }
    }

    pub fn read_op(&self, offset: usize) -> u32 {
        unsafe { read_volatile((self.op_base + offset) as *const u32) }
    }

    pub fn write_op(&self, offset: usize, value: u32) {
        unsafe { write_volatile((self.op_base + offset) as *mut u32, value) }
    }

    pub fn set_op_bits(&self, offset: usize, mask: u32) {
        self.write_op(offset, self.read_op(offset) | mask);
    }

    pub fn clear_op_bits(&self, offset: usize, mask: u32) {
        self.write_op(offset, self.read_op(offset) & !mask);
    }

    pub fn port_sc_offset(port: usize) -> usize {
        PORT_SC_BASE + port * 4
    }

    pub fn read_port_sc(&self, port: usize) -> u32 {
        self.read_op(Self::port_sc_offset(port))
    }

    pub fn write_port_sc(&self, port: usize, value: u32) {
        self.write_op(Self::port_sc_offset(port), value);
    }

    pub fn set_port_sc_bits(&self, port: usize, mask: u32) {
        self.write_port_sc(port, self.read_port_sc(port) | mask);
    }

    pub fn clear_port_sc_bits(&self, port: usize, mask: u32) {
        self.write_port_sc(port, self.read_port_sc(port) & !mask);
    }
}
