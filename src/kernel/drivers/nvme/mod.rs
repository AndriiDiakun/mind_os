mod dma;
mod identify;
mod queue;
pub mod regs;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::Cell;
use core::sync::atomic::{AtomicBool, Ordering};
use dma::{DmaMemory, MAX_IN_FLIGHT, SLOT_SECTORS};
use queue::QueuePair;
use regs::*;
use crate::kernel::drivers::block::{BlockDevice, SECTOR_SIZE};
use crate::kernel::drivers::pci;
use crate::kernel::fs::FsError;
use crate::kernel::interrupts::{apic, dispatch, idt};
use crate::kernel::memory::paging::kpti;
use crate::kernel::task::{block_on, wait_until};
use crate::kernel::utils::bootlog;
use crate::kernel::utils::timer;
use x86_64::structures::idt::InterruptStackFrame;

const TIMEOUT_MS: u64 = 3000;
const NVME_VECTOR: usize = 0x43;
const IO_QUEUE_ID: u32 = 1;
const ADMIN_QUEUE_ID: u32 = 0;

static HANDLER_READY: AtomicBool = AtomicBool::new(false);

fn register_handler() -> bool {
    if HANDLER_READY.load(Ordering::Relaxed) {
        return true;
    }
    if dispatch::register(NVME_VECTOR, "nvme", irq_handler) {
        idt::install(NVME_VECTOR);
        HANDLER_READY.store(true, Ordering::Relaxed);
        true
    } else {
        false
    }
}

#[derive(Clone, Copy)]
struct BatchItem {
    cid: u16,
    lba: u32,
    sectors: u32,
}

impl BatchItem {
    const EMPTY: Self = Self {
        cid: 0,
        lba: 0,
        sectors: 0,
    };
}

pub struct NvmeDrive {
    id: u8,
    model: String,
    sectors_total: u32,
    nsid: u32,
    max_sectors: u32,
    regs: NvmeRegs,
    memory: DmaMemory,
    doorbell_stride: usize,
    admin: QueuePair,
    io: QueuePair,
    next_cid: Cell<u16>,
}

impl Drop for NvmeDrive {
    fn drop(&mut self) {
        self.regs.write(CC, 0);
    }
}

impl NvmeDrive {
    fn init(regs: NvmeRegs, memory: DmaMemory, id: u8) -> Option<Self> {
        let cap = regs.read64(CAP);
        if cap & CAP_MQES_MASK == 0 {
            return None;
        }
        let doorbell_stride = 4usize << ((cap >> CAP_DSTRD_SHIFT) & CAP_DSTRD_MASK);

        regs.write(CC, 0);
        if !Self::wait_not_rdy(&regs) {
            return None;
        }

        regs.write64(ASQ, memory.admin_sq_entry(0) as u64);
        regs.write64(ACQ, memory.admin_cq_entry(0) as u64);
        regs.write(
            AQA,
            (ADMIN_QUEUE_ENTRIES - 1) | ((ADMIN_QUEUE_ENTRIES - 1) << 16),
        );
        regs.write(CC, CC_EN | CC_IOSQES | CC_IOCQES);
        if !Self::wait_rdy(&regs) {
            return None;
        }

        let admin = QueuePair::new(
            memory.admin_sq_entry(0),
            memory.admin_cq_entry(0),
            ADMIN_QUEUE_ENTRIES,
        );
        let io = QueuePair::new(
            memory.io_sq_entry(0),
            memory.io_cq_entry(0),
            IO_QUEUE_ENTRIES,
        );

        let mut drive = Self {
            id,
            model: String::from("NVMe Harddisk"),
            sectors_total: 0,
            nsid: NSID_FIRST,
            max_sectors: SLOT_SECTORS,
            regs,
            memory,
            doorbell_stride,
            admin,
            io,
            next_cid: Cell::new(0),
        };

        let controller_id = drive.identify_controller();
        if !drive.identify_namespace() {
            bootlog::log("NVMe: identify ns failed\n");
            return None;
        }
        if !drive.create_io_queues() {
            bootlog::log("NVMe: create io queues failed\n");
            return None;
        }
        if drive.sectors_total == 0 {
            bootlog::log("NVMe: nsze zero\n");
            return None;
        }
        if controller_id.len() >= 4 {
            drive.model = controller_id;
        }
        Some(drive)
    }

    fn wait_rdy(regs: &NvmeRegs) -> bool {
        block_on(wait_until(TIMEOUT_MS, || {
            if regs.read(CSTS) & CSTS_RDY != 0 {
                Some(true)
            } else {
                None
            }
        }))
    }

    fn wait_not_rdy(regs: &NvmeRegs) -> bool {
        block_on(wait_until(TIMEOUT_MS, || {
            if regs.read(CSTS) & CSTS_RDY == 0 {
                Some(true)
            } else {
                None
            }
        }))
    }

    fn identify_controller(&mut self) -> String {
        let cid = self.advance_cid();
        let mut entry = SubmissionEntry::zeroed();
        entry.identify(cid, 0, CNS_CONTROLLER, self.memory.identify_address());
        if !self.admin_command(&entry, cid) {
            return String::new();
        }
        let data = unsafe {
            core::slice::from_raw_parts(self.memory.identify_ptr(), IDENTIFY_DATA_BYTES)
        };
        let info = identify::controller(data);
        if let Some(limit) = info.max_sectors {
            self.max_sectors = limit.clamp(1, SLOT_SECTORS);
        }
        if info.model.len() >= 4 {
            info.model
        } else {
            String::new()
        }
    }

    fn identify_namespace(&mut self) -> bool {
        let cid = self.advance_cid();
        let mut entry = SubmissionEntry::zeroed();
        entry.identify(cid, NSID_FIRST, CNS_NAMESPACE, self.memory.identify_address());
        if !self.admin_command(&entry, cid) {
            return false;
        }
        let data = unsafe {
            core::slice::from_raw_parts(self.memory.identify_ptr(), IDENTIFY_DATA_BYTES)
        };
        self.sectors_total = identify::namespace_sectors(data).min(u32::MAX as u64) as u32;
        true
    }

    fn create_io_queues(&mut self) -> bool {
        let cid = self.advance_cid();
        let mut cq_entry = SubmissionEntry::zeroed();
        cq_entry.create_io_cq(cid, IO_QUEUE_ID, IO_QUEUE_ENTRIES, self.memory.io_cq_address());
        if !self.admin_command(&cq_entry, cid) {
            return false;
        }
        let cid = self.advance_cid();
        let mut sq_entry = SubmissionEntry::zeroed();
        sq_entry.create_io_sq(
            cid,
            IO_QUEUE_ID,
            IO_QUEUE_ENTRIES,
            IO_QUEUE_ID,
            self.memory.io_sq_address(),
        );
        self.admin_command(&sq_entry, cid)
    }

    fn advance_cid(&self) -> u16 {
        let cid = self.next_cid.get();
        self.next_cid.set((cid + 1) & 0xFFFF);
        cid
    }

    fn sq_doorbell(&self, queue_id: u32) -> usize {
        self.regs
            .doorbell_offset(queue_id, false, self.doorbell_stride)
    }

    fn cq_doorbell(&self, queue_id: u32) -> usize {
        self.regs
            .doorbell_offset(queue_id, true, self.doorbell_stride)
    }

    fn admin_command(&self, entry: &SubmissionEntry, cid: u16) -> bool {
        self.admin.push(entry);
        self.regs.write(self.sq_doorbell(ADMIN_QUEUE_ID), self.admin.tail());
        let ok = self
            .wait_completion(&self.admin, cid)
            .map(|completion| completion.status() == STATUS_SUCCESS)
            .unwrap_or(false);
        self.regs.write(self.cq_doorbell(ADMIN_QUEUE_ID), self.admin.head());
        ok
    }

    fn wait_completion(&self, queue: &QueuePair, cid: u16) -> Option<CompletionEntry> {
        let found: Cell<Option<CompletionEntry>> = Cell::new(None);
        let matched = block_on(wait_until(TIMEOUT_MS, || {
            while let Some(completion) = queue.pop() {
                if completion.cid() == cid {
                    found.set(Some(completion));
                    return Some(true);
                }
            }
            None
        }));
        if matched {
            found.get()
        } else {
            None
        }
    }

    fn run_batch(&self, opc: u8, items: &[BatchItem]) -> bool {
        if items.is_empty() {
            return true;
        }
        for (slot, item) in items.iter().enumerate() {
            let mut entry = SubmissionEntry::zeroed();
            entry.io(
                opc,
                item.cid,
                self.nsid,
                item.lba as u64,
                item.sectors as u16,
                self.memory.slot_address(slot),
                self.memory.prp_second(slot, item.sectors as usize * SECTOR_SIZE),
            );
            self.io.push(&entry);
        }
        self.regs.write(self.sq_doorbell(IO_QUEUE_ID), self.io.tail());

        let mut completed = 0usize;
        let mut failed = false;
        let finished = block_on(wait_until(TIMEOUT_MS, || {
            while let Some(completion) = self.io.pop() {
                if items.iter().any(|item| item.cid == completion.cid()) {
                    completed += 1;
                    if completion.status() != STATUS_SUCCESS {
                        failed = true;
                    }
                }
            }
            if completed == items.len() {
                Some(true)
            } else {
                None
            }
        }));
        self.regs.write(self.cq_doorbell(IO_QUEUE_ID), self.io.head());
        finished && !failed
    }

    fn flush(&self) -> bool {
        let cid = self.advance_cid();
        let mut entry = SubmissionEntry::zeroed();
        entry.flush(cid, self.nsid);
        self.io.push(&entry);
        self.regs.write(self.sq_doorbell(IO_QUEUE_ID), self.io.tail());
        let finished = block_on(wait_until(TIMEOUT_MS, || {
            while let Some(completion) = self.io.pop() {
                if completion.cid() == cid {
                    return Some(completion.status() == STATUS_SUCCESS);
                }
            }
            None
        }));
        self.regs.write(self.cq_doorbell(IO_QUEUE_ID), self.io.head());
        finished
    }

    fn fill_batch(&self, start_lba: u32, count: u32, items: &mut [BatchItem]) -> (usize, u32) {
        let mut used = 0usize;
        let mut lba = start_lba;
        let mut sectors = 0u32;
        while used < MAX_IN_FLIGHT && sectors < count {
            let run = (count - sectors).min(self.max_sectors);
            items[used] = BatchItem {
                cid: self.advance_cid(),
                lba,
                sectors: run,
            };
            used += 1;
            lba += run;
            sectors += run;
        }
        (used, sectors)
    }
}

impl BlockDevice for NvmeDrive {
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
            let mut items = [BatchItem::EMPTY; MAX_IN_FLIGHT];
            let (used, sectors) = self.fill_batch(start_lba + done, count - done, &mut items);
            if !self.run_batch(OP_IO_READ, &items[..used]) {
                return Err(FsError::ReadError);
            }
            let mut copied = 0u32;
            for (slot, item) in items[..used].iter().enumerate() {
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        self.memory.slot_ptr(slot),
                        buf.as_mut_ptr().add((done + copied) as usize * SECTOR_SIZE),
                        item.sectors as usize * SECTOR_SIZE,
                    );
                }
                copied += item.sectors;
            }
            done += sectors;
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
            let mut items = [BatchItem::EMPTY; MAX_IN_FLIGHT];
            let (used, sectors) = self.fill_batch(start_lba + done, count - done, &mut items);
            let mut copied = 0u32;
            for (slot, item) in items[..used].iter().enumerate() {
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        buf.as_ptr().add((done + copied) as usize * SECTOR_SIZE),
                        self.memory.slot_ptr(slot),
                        item.sectors as usize * SECTOR_SIZE,
                    );
                }
                copied += item.sectors;
            }
            if !self.run_batch(OP_IO_WRITE, &items[..used]) {
                return Err(FsError::WriteError);
            }
            done += sectors;
        }
        Ok(())
    }

    fn sync(&self) {
        if !self.flush() {
            bootlog::log(&format!("NVMe: drive {} flush failed\n", self.id));
        }
    }
}

pub fn detect(start_id: u8) -> Vec<Box<dyn BlockDevice>> {
    let started = timer::uptime_ms();
    let mut devices: Vec<Box<dyn BlockDevice>> = Vec::new();
    let controllers = pci::find_nvme_controllers();
    let mut next_id = start_id;
    for controller in controllers {
        let regs = NvmeRegs::new(controller.bar0 as usize);
        let Some(memory) = DmaMemory::new() else {
            continue;
        };
        if controller.enable_msix(NVME_VECTOR as u8) && register_handler() {
            bootlog::log(&format!(
                "NVMe: MSI-X vector 0x{:02X}, interrupt mode\n",
                NVME_VECTOR
            ));
        } else {
            bootlog::log("NVMe: MSI-X unavailable, polling mode\n");
        }
        match NvmeDrive::init(regs, memory, next_id) {
            Some(drive) => {
                bootlog::log(&format!(
                    "NVMe: drive on controller {}: {} ({} sectors)\n",
                    next_id,
                    drive.model(),
                    drive.sectors()
                ));
                devices.push(Box::new(drive));
                next_id += 1;
            }
            None => {}
        }
    }
    bootlog::log(&format!(
        "NVMe: probe done in {} ms\n",
        timer::uptime_ms().wrapping_sub(started)
    ));
    devices
}

extern "x86-interrupt" fn irq_handler(_frame: InterruptStackFrame) {
    let from_user = kpti::enter_from();
    {
        let _guard = dispatch::enter(dispatch::CLASS_DEVICE);
        apic::end_of_interrupt();
    }
    kpti::leave_to(from_user);
}
