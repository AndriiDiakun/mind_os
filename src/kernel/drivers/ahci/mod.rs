pub mod regs;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::alloc::Layout;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, Ordering};
use regs::*;
use crate::kernel::drivers::ata_identify;
use crate::kernel::drivers::block::{BlockDevice, SECTOR_SIZE};
use crate::kernel::drivers::pci;
use crate::kernel::fs::FsError;
use crate::kernel::interrupts::{apic, dispatch, idt};
use crate::kernel::memory::paging::kpti;
use crate::kernel::task::{block_on, wait_until};
use crate::kernel::utils::bootlog;
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::timer;
use x86_64::structures::idt::InterruptStackFrame;

const TIMEOUT_MS: u64 = 3000;
const LINK_TIMEOUT_MS: u64 = 1000;
const SIG_TIMEOUT_MS: u64 = 300;
const COMRESET_HOLD_MS: u64 = 120;
const LINK_DISABLE_MS: u64 = 20;
const AHCI_VECTOR: usize = 0x42;
const MAX_DMA_SECTORS: u16 = 128;

static HANDLER_READY: AtomicBool = AtomicBool::new(false);
static PORT_IS_ADDRS: SpinMutex<Vec<usize>> = SpinMutex::new(Vec::new());

fn register_handler() -> bool {
    if HANDLER_READY.load(Ordering::Relaxed) {
        return true;
    }
    if dispatch::register(AHCI_VECTOR, "ahci", irq_handler) {
        idt::install(AHCI_VECTOR);
        HANDLER_READY.store(true, Ordering::Relaxed);
        true
    } else {
        false
    }
}

struct PortMemory {
    phys_base: usize,
    layout: Layout,
}

impl PortMemory {
    fn new() -> Option<Self> {
        let layout = Layout::from_size_align(
            COMMAND_LIST_BYTES + FIS_RECEIVE_BYTES + COMMAND_TABLE_BYTES,
            ALL_PORTS_ALIGNMENT,
        )
        .ok()?;
        let base = unsafe { alloc::alloc::alloc(layout) as usize };
        if base == 0 {
            return None;
        }
        unsafe {
            for offset in 0..layout.size() {
                core::ptr::write_volatile((base + offset) as *mut u8, 0);
            }
        }
        Some(Self { phys_base: base, layout })
    }

    fn clb(&self) -> usize {
        self.phys_base
    }

    fn fb(&self) -> usize {
        self.phys_base + COMMAND_LIST_BYTES
    }

    fn table(&self) -> usize {
        self.phys_base + COMMAND_LIST_BYTES + FIS_RECEIVE_BYTES
    }
}

impl Drop for PortMemory {
    fn drop(&mut self) {
        unsafe { alloc::alloc::dealloc(self.phys_base as *mut u8, self.layout) };
    }
}

pub struct AhciDrive {
    id: u8,
    model: String,
    sectors_total: u32,
    lba48: bool,
    port: VolatileRegs,
    memory: PortMemory,
}

impl Drop for AhciDrive {
    fn drop(&mut self) {
        Self::stop_engine(&self.port);
    }
}

impl AhciDrive {
    fn init(regs: VolatileRegs, memory: PortMemory, id: u8, port_index: u32) -> Option<Self> {
        Self::stop_engine(&regs);
        regs.write(PORT_SERR, 0xFFFF_FFFF);
        let det = regs.read(PORT_SSTS) & 0x0F;
        if det != PORT_SSTS_DET_PRESENT {
            let sig = regs.read(PORT_SIG);
            if det == PORT_SSTS_DET_NONE
                || (det == PORT_SSTS_DET_OFFLINE && sig == PORT_SIG_UNASSIGNED)
            {
                bootlog::log(&format!(
                    "AHCI: port {}: no device attached (ssts.det={}, sig={:#010x})\n",
                    port_index, det, sig
                ));
                return None;
            }
            bootlog::log(&format!(
                "AHCI: port {}: device presence detected but link down (ssts.det={}), waiting\n",
                port_index, det
            ));
            if det == PORT_SSTS_DET_OFFLINE {
                bootlog::log(&format!(
                    "AHCI: port {}: interface offline (det=4), cycling link power\n",
                    port_index
                ));
                Self::cycle_link(&regs);
            }
            if !Self::wait_det(&regs, LINK_TIMEOUT_MS) {
                Self::comreset(&regs);
            }
            if regs.read(PORT_SSTS) & 0x0F != PORT_SSTS_DET_PRESENT {
                bootlog::log(&format!(
                    "AHCI: port {}: link never came up (ssts.det={}, sig={:#010x}, tfd={:#04x})\n",
                    port_index,
                    regs.read(PORT_SSTS) & 0x0F,
                    regs.read(PORT_SIG),
                    regs.read(PORT_TFD) & 0xFF
                ));
                return None;
            }
        }
        let mut sig = regs.read(PORT_SIG);
        if sig == 0xFFFF_FFFF {
            block_on(wait_until(SIG_TIMEOUT_MS, || {
                if regs.read(PORT_SIG) != 0xFFFF_FFFF {
                    Some(true)
                } else {
                    None
                }
            }));
            sig = regs.read(PORT_SIG);
        }
        bootlog::log(&format!(
            "AHCI: port {}: link up (ssts.det={}, sig={:#010x})\n",
            port_index,
            regs.read(PORT_SSTS) & 0x0F,
            sig
        ));
        if sig != PORT_SIG_SATA {
            bootlog::log(&format!(
                "AHCI: port {}: not a SATA drive (sig={:#010x}, expected {:#010x})\n",
                port_index, sig, PORT_SIG_SATA
            ));
            return None;
        }

        regs.write(PORT_CLB, split_address(memory.clb() as u64).0);
        regs.write(PORT_CLBU, split_address(memory.clb() as u64).1);
        regs.write(PORT_FB, split_address(memory.fb() as u64).0);
        regs.write(PORT_FBU, split_address(memory.fb() as u64).1);
        regs.write(PORT_IS, 0xFFFF_FFFF);
        regs.write(PORT_CMD, regs.read(PORT_CMD) | PORT_CMD_FRE);
        regs.write(PORT_CMD, regs.read(PORT_CMD) | PORT_CMD_ST);

        let mut drive = Self {
            id,
            model: String::from("AHCI Harddisk"),
            sectors_total: 0,
            lba48: false,
            port: regs,
            memory,
        };
        let mut identify = [0u8; SECTOR_SIZE];
        if !drive.transfer(ATA_CMD_IDENTIFY, 0xE0, 0, 1, false, identify.as_mut_ptr()) {
            bootlog::log(&format!(
                "AHCI: port {}: IDENTIFY failed (tfd={:#04x}, ci={:#x})\n",
                port_index,
                drive.port.read(PORT_TFD) & 0xFF,
                drive.port.read(PORT_CI)
            ));
            return None;
        }
        let words: Vec<u16> = identify
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let info = ata_identify::parse(&words)?;
        if !info.model.is_empty() {
            drive.model = info.model;
        }
        drive.sectors_total = info.sectors;
        drive.lba48 = info.lba48;
        Some(drive)
    }

    fn stop_engine(regs: &VolatileRegs) {
        let mut cmd = regs.read(PORT_CMD);
        cmd &= !(PORT_CMD_ST | PORT_CMD_FRE);
        regs.write(PORT_CMD, cmd);
        block_on(wait_until(TIMEOUT_MS, || {
            if regs.read(PORT_CMD) & (PORT_CMD_CR | PORT_CMD_FR) == 0 {
                Some(true)
            } else {
                None
            }
        }));
    }

    fn transfer(
        &self,
        command: u8,
        device: u8,
        lba: u64,
        count: u16,
        lba48: bool,
        data: *mut u8,
    ) -> bool {
        let table = self.memory.table() as *mut CommandTable;
        let fis = build_command_fis(command, device, lba, count, lba48);
        unsafe {
            (*table).program(&fis, data as u64, (count as usize * SECTOR_SIZE - 1) as u32);
        }

        let clb = self.memory.clb();
        unsafe {
            core::ptr::write_volatile(
                clb as *mut u32,
                CMD_HEADER_OPTS_CFL_READ | (1 << CMD_HEADER_PRDTL_SHIFT),
            );
            core::ptr::write_volatile((clb + 4) as *mut u32, 0);
            core::ptr::write_volatile((clb + PORT_CTBA) as *mut u64, self.memory.table() as u64);
        }

        self.port.write(PORT_IS, 0xFFFF_FFFF);
        self.port.write(PORT_CI, 1);
        let done = self.wait_command_done();
        if !done {
            return false;
        }
        self.port.read(PORT_TFD) & PORT_TFD_ERR == 0
    }

    fn dma(&self, write: bool, lba: u32, count: u16, data: *mut u8) -> bool {
        let (command, device, lba48) = if self.lba48 {
            let command = if write {
                ATA_CMD_WRITE_DMA_EXT
            } else {
                ATA_CMD_READ_DMA_EXT
            };
            (command, 0xE0, true)
        } else {
            let command = if write {
                ATA_CMD_WRITE_DMA
            } else {
                ATA_CMD_READ_DMA
            };
            (command, 0xE0 | ((lba >> 24) & 0x0F) as u8, false)
        };
        self.transfer(command, device, lba as u64, count, lba48, data)
    }

    fn flush(&self) -> bool {
        let table = self.memory.table() as *mut CommandTable;
        let fis = build_command_fis(ATA_CMD_FLUSH_CACHE_EXT, 0xE0, 0, 0, true);
        unsafe {
            (*table).program(&fis, 0, 0);
        }
        let clb = self.memory.clb();
        unsafe {
            core::ptr::write_volatile(clb as *mut u32, CMD_HEADER_OPTS_CFL_READ);
            core::ptr::write_volatile((clb + 4) as *mut u32, 0);
            core::ptr::write_volatile((clb + PORT_CTBA) as *mut u64, self.memory.table() as u64);
        }
        self.port.write(PORT_IS, 0xFFFF_FFFF);
        self.port.write(PORT_CI, 1);
        self.wait_command_done() && self.port.read(PORT_TFD) & PORT_TFD_ERR == 0
    }

    fn wait_command_done(&self) -> bool {
        block_on(wait_until(TIMEOUT_MS, || {
            if self.port.read(PORT_CI) & 1 == 0 {
                Some(true)
            } else {
                None
            }
        }))
    }

    fn wait_det(regs: &VolatileRegs, timeout_ms: u64) -> bool {
        block_on(wait_until(timeout_ms, || {
            if regs.read(PORT_SSTS) & 0x0F == PORT_SSTS_DET_PRESENT {
                Some(true)
            } else {
                None
            }
        }))
    }

    fn comreset(regs: &VolatileRegs) {
        bootlog::log("AHCI: issuing COMRESET to restart the link\n");
        let sctl = regs.read(PORT_SCTL) & !0x0F;
        regs.write(PORT_SCTL, sctl | 0x01);
        block_on(wait_until(COMRESET_HOLD_MS, || Some(true)));
        regs.write(PORT_SCTL, sctl);
    }

    fn cycle_link(regs: &VolatileRegs) {
        let sctl = regs.read(PORT_SCTL) & !0x0F;
        regs.write(PORT_SCTL, sctl);
        block_on(wait_until(LINK_DISABLE_MS, || Some(true)));
        regs.write(PORT_SCTL, sctl | 0x01);
        block_on(wait_until(COMRESET_HOLD_MS, || Some(true)));
        regs.write(PORT_SCTL, sctl);
    }
}

impl BlockDevice for AhciDrive {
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
        let Some(bytes) = crate::kernel::drivers::block_range::sector_buffer_bytes(
            count,
            SECTOR_SIZE,
        ) else {
            return Err(FsError::BufferTooSmall);
        };
        if buf.len() < bytes {
            return Err(FsError::BufferTooSmall);
        }
        if !crate::kernel::drivers::block_range::valid_lba_range(
            start_lba,
            count,
            self.sectors_total,
        ) {
            return Err(FsError::ReadError);
        }
        let mut done = 0u32;
        while done < count {
            let run = (count - done).min(MAX_DMA_SECTORS as u32);
            let offset = done as usize * SECTOR_SIZE;
            let data = unsafe { buf.as_mut_ptr().add(offset) };
            if !self.dma(false, start_lba + done, run as u16, data) {
                return Err(FsError::ReadError);
            }
            done += run;
        }
        Ok(())
    }

    fn write_sectors(&self, start_lba: u32, count: u32, buf: &[u8]) -> Result<(), FsError> {
        if count == 0 {
            return Ok(());
        }
        let Some(bytes) = crate::kernel::drivers::block_range::sector_buffer_bytes(
            count,
            SECTOR_SIZE,
        ) else {
            return Err(FsError::BufferTooSmall);
        };
        if buf.len() < bytes {
            return Err(FsError::BufferTooSmall);
        }
        if !crate::kernel::drivers::block_range::valid_lba_range(
            start_lba,
            count,
            self.sectors_total,
        ) {
            return Err(FsError::WriteError);
        }
        let mut done = 0u32;
        while done < count {
            let run = (count - done).min(MAX_DMA_SECTORS as u32);
            let offset = done as usize * SECTOR_SIZE;
            let data = unsafe { buf.as_ptr().add(offset) as *mut u8 };
            if !self.dma(true, start_lba + done, run as u16, data) {
                return Err(FsError::WriteError);
            }
            done += run;
        }
        Ok(())
    }

    fn sync(&self) {
        if !self.flush() {
            bootlog::log(&format!("AHCI: drive {} flush failed\n", self.id));
        }
    }
}

pub fn detect(start_id: u8) -> Vec<Box<dyn BlockDevice>> {
    let started = timer::uptime_ms();
    let mut devices: Vec<Box<dyn BlockDevice>> = Vec::new();
    let controllers = pci::find_ahci_controllers();
    if controllers.is_empty() {
        return devices;
    }

    let mut next_id = start_id;
    for controller in controllers {
        bootlog::log(&format!("AHCI: probing ABAR {:#x}\n", controller.abar));
        let mut irq_ok = controller.enable_msi(AHCI_VECTOR as u8);
        if irq_ok && register_handler() {
            bootlog::log(&format!("AHCI: MSI vector 0x{:02X}, interrupt mode\n", AHCI_VECTOR));
        } else {
            irq_ok = false;
            bootlog::log("AHCI: MSI unavailable, polling mode\n");
        }

        let hba = VolatileRegs::new(controller.abar as usize);
        let ghc = hba.read(HBA_GHC);
        if ghc & HBA_GHC_AE == 0 {
            hba.write(HBA_GHC, ghc | HBA_GHC_AE);
        }
        if irq_ok {
            hba.write(HBA_GHC, hba.read(HBA_GHC) | HBA_GHC_IE);
        }

        let implemented = hba.read(HBA_PI);
        bootlog::log(&format!("AHCI: ports implemented mask {:#010x}\n", implemented));
        for port_index in 0..32u32 {
            if implemented & (1 << port_index) == 0 {
                continue;
            }
            let port_base =
                controller.abar as usize + PORT_REGS_OFFSET + port_index as usize * PORT_STRIDE;
            let regs = VolatileRegs::new(port_base);
            let Some(memory) = PortMemory::new() else {
                bootlog::log(&format!(
                    "AHCI: port {}: no memory for command structures\n",
                    port_index
                ));
                continue;
            };
            if irq_ok {
                regs.write(PORT_IE, PORT_IE_DHRE);
                PORT_IS_ADDRS.lock().push(port_base + PORT_IS);
            }
            if let Some(drive) = AhciDrive::init(regs, memory, next_id, port_index) {
                bootlog::log(&format!(
                    "AHCI: SATA drive on port {}: {} ({} sectors)\n",
                    port_index,
                    drive.model(),
                    drive.sectors()
                ));
                devices.push(Box::new(drive));
                next_id += 1;
            }
        }
    }
    bootlog::log(&format!(
        "AHCI: probe done in {} ms\n",
        timer::uptime_ms().wrapping_sub(started)
    ));
    devices
}

extern "x86-interrupt" fn irq_handler(_frame: InterruptStackFrame) {
    let from_user = kpti::enter_from();
    {
        let _guard = dispatch::enter(dispatch::CLASS_DEVICE);
        for addr in PORT_IS_ADDRS.lock().iter() {
            unsafe {
                let pending = read_volatile(*addr as *const u32);
                if pending != 0 {
                    write_volatile(*addr as *mut u32, pending);
                }
            }
        }
        apic::end_of_interrupt();
    }
    kpti::leave_to(from_user);
}
