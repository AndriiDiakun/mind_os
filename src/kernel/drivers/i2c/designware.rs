use core::ptr::{read_volatile, write_volatile};

use crate::kernel::utils::{bootlog, timer};

const IC_CON: usize = 0x00;
const IC_TAR: usize = 0x04;
const IC_DATA_CMD: usize = 0x10;
const IC_SS_SCL_HCNT: usize = 0x14;
const IC_SS_SCL_LCNT: usize = 0x18;
const IC_FS_SCL_HCNT: usize = 0x1C;
const IC_FS_SCL_LCNT: usize = 0x20;
const IC_INTR_MASK: usize = 0x30;
const IC_RAW_INTR_STAT: usize = 0x34;
const IC_RX_TL: usize = 0x38;
const IC_TX_TL: usize = 0x3C;
const IC_CLR_RX_UNDER: usize = 0x44;
const IC_CLR_RX_OVER: usize = 0x48;
const IC_CLR_TX_OVER: usize = 0x4C;
const IC_CLR_TX_ABRT: usize = 0x54;
const IC_CLR_STOP_DET: usize = 0x60;
const IC_CLR_START_DET: usize = 0x64;
const IC_ENABLE: usize = 0x6C;
const IC_STATUS: usize = 0x70;
const IC_TXFLR: usize = 0x74;
const IC_RXFLR: usize = 0x78;
const IC_TX_ABRT_SOURCE: usize = 0x80;
const IC_DMA_CR: usize = 0x88;
const IC_ENABLE_STATUS: usize = 0x9C;
const IC_COMP_PARAM_1: usize = 0xF4;
const IC_COMP_VERSION: usize = 0xF8;
const IC_COMP_TYPE: usize = 0xFC;

const COMP_TYPE_DESIGNWARE: u32 = super::DESIGNWARE_COMPONENT;

const CON_MASTER: u32 = 0x0001;
const CON_SPEED_STANDARD: u32 = 0x0002;
const CON_SPEED_FAST: u32 = 0x0004;
const CON_SPEED_MASK: u32 = 0x0006;
const CON_10BIT_MASTER: u32 = 0x0010;
const CON_RESTART_ENABLE: u32 = 0x0020;
const CON_SLAVE_DISABLE: u32 = 0x0040;

const ENABLE_ENABLE: u32 = 0x0001;
const ENABLE_ABORT: u32 = 0x0002;

const STATUS_ACTIVITY: u32 = 0x0001;
const STATUS_TFNF: u32 = 0x0002;
const STATUS_RFNE: u32 = 0x0008;
const STATUS_MST_ACTIVITY: u32 = 0x0020;
const STATUS_BUSY: u32 = STATUS_ACTIVITY | STATUS_MST_ACTIVITY;

const RAW_TX_ABRT: u32 = 0x0040;
const RAW_STOP_DET: u32 = 0x0200;

const DATA_CMD_READ: u32 = 0x0100;
const DATA_CMD_STOP: u32 = 0x0200;
const DATA_CMD_RESTART: u32 = 0x0400;

const DISABLE_TIMEOUT_MS: u64 = 50;
const IDLE_TIMEOUT_MS: u64 = 50;
const TRANSACTION_BASE_MS: u64 = 100;
const TRANSACTION_PER_BYTE_MS: u64 = 1;
const SPIN_LIMIT: u32 = 4_000_000;

pub struct DesignWareI2c {
    base: usize,
    rx_depth: u32,
}

impl DesignWareI2c {
    pub fn new(base: u64) -> Result<Self, super::I2cError> {
        let base = base as usize;
        let comp = unsafe { read_volatile((base + IC_COMP_TYPE) as *const u32) };
        if comp != COMP_TYPE_DESIGNWARE {
            return Err(super::I2cError::NotDesignWare);
        }
        let version = unsafe { read_volatile((base + IC_COMP_VERSION) as *const u32) };
        let params = unsafe { read_volatile((base + IC_COMP_PARAM_1) as *const u32) };
        let tx_depth = ((params >> 16) & 0xFF) + 1;
        let rx_depth = ((params >> 8) & 0xFF) + 1;
        let con = unsafe { read_volatile((base + IC_CON) as *const u32) };
        let ss_h = unsafe { read_volatile((base + IC_SS_SCL_HCNT) as *const u32) };
        let ss_l = unsafe { read_volatile((base + IC_SS_SCL_LCNT) as *const u32) };
        let fs_h = unsafe { read_volatile((base + IC_FS_SCL_HCNT) as *const u32) };
        let fs_l = unsafe { read_volatile((base + IC_FS_SCL_LCNT) as *const u32) };
        let standard_ready = ss_h != 0 && ss_l != 0;
        let fast_ready = fs_h != 0 && fs_l != 0;
        let speed = con & CON_SPEED_MASK;
        let chosen = if speed == CON_SPEED_STANDARD && standard_ready {
            CON_SPEED_STANDARD
        } else if speed == CON_SPEED_FAST && fast_ready {
            CON_SPEED_FAST
        } else if standard_ready {
            CON_SPEED_STANDARD
        } else if fast_ready {
            CON_SPEED_FAST
        } else {
            return Err(super::I2cError::Unclocked);
        };
        let configured = (con & !(CON_SPEED_MASK | CON_10BIT_MASTER))
            | chosen
            | CON_MASTER
            | CON_RESTART_ENABLE
            | CON_SLAVE_DISABLE;
        let mut bus = Self { base, rx_depth };
        bus.disable()?;
        bus.write_reg(IC_CON, configured);
        bus.write_reg(IC_INTR_MASK, 0);
        bus.write_reg(IC_RX_TL, 0);
        bus.write_reg(IC_TX_TL, 0);
        bus.write_reg(IC_DMA_CR, 0);
        bus.clear();
        bus.enable();
        bootlog::log(&alloc::format!(
            "I2C: DesignWare at {:#x}, version {:#010x}, con {:#06x}, speed {}, ss {}/{}, fs {}/{}, fifo tx {}/rx {}\n",
            base,
            version,
            configured,
            if chosen == CON_SPEED_FAST { "fast" } else { "standard" },
            ss_h,
            ss_l,
            fs_h,
            fs_l,
            tx_depth,
            rx_depth
        ));
        Ok(bus)
    }

    fn write_reg(&mut self, offset: usize, value: u32) {
        unsafe {
            write_volatile((self.base + offset) as *mut u32, value);
        }
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
    }

    fn read_reg(&self, offset: usize) -> u32 {
        let value = unsafe { read_volatile((self.base + offset) as *const u32) };
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        value
    }

    fn clear(&mut self) {
        let _ = self.read_reg(IC_CLR_RX_UNDER);
        let _ = self.read_reg(IC_CLR_RX_OVER);
        let _ = self.read_reg(IC_CLR_TX_OVER);
        let _ = self.read_reg(IC_CLR_TX_ABRT);
        let _ = self.read_reg(IC_CLR_STOP_DET);
        let _ = self.read_reg(IC_CLR_START_DET);
    }

    fn drain_rx(&mut self) {
        let mut guard = 0u32;
        while self.read_reg(IC_STATUS) & STATUS_RFNE != 0 && guard < self.rx_depth {
            let _ = self.read_reg(IC_DATA_CMD);
            guard = guard.saturating_add(1);
        }
    }

    fn disable(&mut self) -> Result<(), super::I2cError> {
        self.write_reg(IC_ENABLE, 0);
        let deadline = timer::deadline_ms(DISABLE_TIMEOUT_MS);
        if wait_until(deadline, || self.read_reg(IC_ENABLE_STATUS) & 1 == 0) {
            Ok(())
        } else {
            Err(super::I2cError::Busy)
        }
    }

    fn enable(&mut self) {
        self.write_reg(IC_ENABLE, ENABLE_ENABLE);
        let deadline = timer::deadline_ms(DISABLE_TIMEOUT_MS);
        if !wait_until(deadline, || self.read_reg(IC_ENABLE_STATUS) & 1 != 0) {
            bootlog::log("I2C: controller enable status did not settle\n");
        }
    }

    fn wait_idle(&mut self) -> Result<(), super::I2cError> {
        let deadline = timer::deadline_ms(IDLE_TIMEOUT_MS);
        if wait_until(deadline, || self.read_reg(IC_STATUS) & STATUS_BUSY == 0) {
            Ok(())
        } else {
            Err(super::I2cError::Busy)
        }
    }

    fn recover(&mut self) {
        if self.read_reg(IC_STATUS) & STATUS_MST_ACTIVITY != 0 {
            self.write_reg(IC_ENABLE, ENABLE_ENABLE | ENABLE_ABORT);
            let deadline = timer::deadline_ms(DISABLE_TIMEOUT_MS);
            let _ = wait_until(deadline, || {
                self.read_reg(IC_STATUS) & STATUS_MST_ACTIVITY == 0
            });
        }
        let _ = self.disable();
        self.drain_rx();
        self.clear();
        self.enable();
    }

    fn snapshot(&self) -> super::I2cState {
        super::I2cState {
            status: self.read_reg(IC_STATUS),
            enable: self.read_reg(IC_ENABLE_STATUS),
            raw: self.read_reg(IC_RAW_INTR_STAT),
            abort: self.read_reg(IC_TX_ABRT_SOURCE),
            txflr: self.read_reg(IC_TXFLR),
            rxflr: self.read_reg(IC_RXFLR),
        }
    }

    fn report_state(&self, reason: &str, total: usize, received: usize) {
        bootlog::log(&alloc::format!(
            "I2C: transfer {}, {} B queued, {} B received, {}\n",
            reason,
            total,
            received,
            self.snapshot()
        ));
    }

    fn transfer(
        &mut self,
        address: u8,
        write: &[u8],
        read: &mut [u8],
    ) -> Result<(), super::I2cError> {
        if address > 0x7F || (write.is_empty() && read.is_empty()) {
            return Err(super::I2cError::Invalid);
        }
        if self.wait_idle().is_err() {
            self.recover();
            if self.wait_idle().is_err() {
                self.report_state("bus stuck", 0, 0);
                return Err(super::I2cError::Busy);
            }
        }
        self.drain_rx();
        self.clear();
        self.write_reg(IC_TAR, address as u32);
        let total = write.len() + read.len();
        let deadline = timer::deadline_ms(transaction_budget(total));
        let mut issued = 0usize;
        let mut received = 0usize;
        let mut spins = 0u32;
        loop {
            let raw = self.read_reg(IC_RAW_INTR_STAT);
            if raw & RAW_TX_ABRT != 0 {
                let source = self.read_reg(IC_TX_ABRT_SOURCE);
                self.clear();
                self.recover();
                return Err(super::I2cError::Abort(source));
            }
            let status = self.read_reg(IC_STATUS);
            if issued < total && status & STATUS_TFNF != 0 {
                let reading = issued >= write.len();
                let room = super::pipeline::read_room(
                    self.rx_depth,
                    self.read_reg(IC_RXFLR),
                );
                let ready = !reading
                    || super::pipeline::may_issue_read(
                        room,
                        issued
                            .saturating_sub(write.len())
                            .saturating_sub(received),
                        read.len().saturating_sub(received),
                    );
                if ready {
                    let mut command = if reading {
                        DATA_CMD_READ
                    } else {
                        write[issued] as u32
                    };
                    if issued == write.len() && !write.is_empty() {
                        command |= DATA_CMD_RESTART;
                    }
                    if issued + 1 == total {
                        command |= DATA_CMD_STOP;
                    }
                    self.write_reg(IC_DATA_CMD, command);
                    issued += 1;
                }
            }
            while received < read.len() && self.read_reg(IC_STATUS) & STATUS_RFNE != 0 {
                read[received] = self.read_reg(IC_DATA_CMD) as u8;
                received += 1;
            }
            let stop = raw & RAW_STOP_DET != 0;
            if super::pipeline::transfer_complete(issued, total, received, read.len(), stop) {
                self.clear();
                return Ok(());
            }
            if super::pipeline::transfer_short(issued, total, received, read.len(), stop) {
                self.report_state("short read", total, received);
                self.recover();
                return Err(super::I2cError::Timeout);
            }
            if timer::timeout_elapsed(deadline) || spins >= SPIN_LIMIT {
                self.report_state("timeout", total, received);
                self.recover();
                return Err(super::I2cError::Timeout);
            }
            spins = spins.saturating_add(1);
            core::hint::spin_loop();
        }
    }
}

impl super::I2cBus for DesignWareI2c {
    fn write(&mut self, address: u8, data: &[u8]) -> Result<(), super::I2cError> {
        self.transfer(address, data, &mut [])
    }

    fn read(&mut self, address: u8, read: &mut [u8]) -> Result<(), super::I2cError> {
        self.transfer(address, &[], read)
    }

    fn write_read(
        &mut self,
        address: u8,
        data: &[u8],
        read: &mut [u8],
    ) -> Result<(), super::I2cError> {
        self.transfer(address, data, read)
    }

    fn state(&self) -> Option<super::I2cState> {
        Some(self.snapshot())
    }
}

fn transaction_budget(total: usize) -> u64 {
    TRANSACTION_BASE_MS + total as u64 * TRANSACTION_PER_BYTE_MS
}

fn wait_until(deadline: u64, mut check: impl FnMut() -> bool) -> bool {
    let mut spins = 0u32;
    while !check() {
        if timer::timeout_elapsed(deadline) || spins >= SPIN_LIMIT {
            return false;
        }
        spins = spins.saturating_add(1);
        core::hint::spin_loop();
    }
    true
}
