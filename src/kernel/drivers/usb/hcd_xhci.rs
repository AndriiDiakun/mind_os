use alloc::format;
use alloc::string::String;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

use crate::kernel::drivers::pci::UsbController;
use crate::kernel::drivers::usb::delay_ms;
use crate::kernel::drivers::usb::dma::{DmaMemory, DMA_PAGE_BYTES};
use crate::kernel::drivers::usb::device::{
    DeviceKey, DevicePlacement, DeviceSpeed, Pipe, PipeKind, UsbDevice, UsbTarget, MAX_PIPES,
};
use crate::kernel::drivers::usb::enumerate::enumerate;
use crate::kernel::drivers::usb::error::UsbError;
use crate::kernel::drivers::usb::host::{PortEvent, PortLocation, UsbHost};
use crate::kernel::drivers::usb::hub;
use crate::kernel::drivers::usb::pool::open_slot;
use crate::kernel::drivers::usb::protocol::SetupPacket;
use crate::kernel::drivers::usb::regs::*;
use crate::kernel::drivers::usb::Budget;
use crate::kernel::task::{block_on, wait_until};
use crate::kernel::utils::bootlog;
use crate::kernel::utils::timer;

const TRB_SIZE: usize = 16;
const RING_TRBS: usize = 256;
const RING_USABLE: usize = RING_TRBS - 1;
const EVENT_TRBS: usize = 256;
const EVENT_QUEUE_LIMIT: usize = 64;
const INTERRUPT_TRBS: usize = 16;
const INTERRUPT_SLOT_BYTES: usize = 32;
const DESYNC_LOG_LIMIT: u32 = 8;
const DESYNC_LOG_PERIOD: u32 = 64;

const TRB_NORMAL: u32 = 1;
const TRB_SETUP: u32 = 2;
const TRB_DATA: u32 = 3;
const TRB_STATUS: u32 = 4;
const TRB_LINK: u32 = 6;
const TRB_ENABLE_SLOT: u32 = 9;
const TRB_DISABLE_SLOT: u32 = 10;
const TRB_ADDRESS_DEVICE: u32 = 11;
const TRB_CONFIGURE_ENDPOINT: u32 = 12;
const TRB_EVALUATE_CONTEXT: u32 = 13;
const TRB_RESET_ENDPOINT: u32 = 14;
const TRB_STOP_ENDPOINT: u32 = 15;
const TRB_SET_DEQUEUE: u32 = 16;
const TRB_NOOP_COMMAND: u32 = 23;
const TRB_TRANSFER_EVENT: u32 = 32;
const TRB_COMMAND_COMPLETION: u32 = 33;

const TRB_CYCLE: u32 = 1 << 0;
const TRB_TC: u32 = 1 << 1;
const TRB_IOC: u32 = 1 << 5;
const TRB_IDT: u32 = 1 << 6;
const TRB_DIR_IN: u32 = 1 << 16;
const TRB_TYPE_SHIFT: u32 = 10;
const TRB_TRT_SHIFT: u32 = 16;
const TRB_EP_INDEX_SHIFT: u32 = 16;

const COMP_SUCCESS: u8 = 1;
const COMP_USB_TRANSACTION: u8 = 4;
const COMP_TRB: u8 = 5;
const COMP_STALL: u8 = 6;
const COMP_NO_SLOTS: u8 = 9;
const COMP_SHORT_PACKET: u8 = 13;
const COMP_PARAMETER: u8 = 17;
const COMP_CONTEXT_STATE: u8 = 19;

const SLOT_SPEED_FULL: u32 = 1;
const SLOT_SPEED_LOW: u32 = 2;
const SLOT_SPEED_HIGH: u32 = 3;
const SLOT_SPEED_SUPER: u32 = 4;

const SLOT_CONTEXT_ENTRIES_SHIFT: u32 = 27;
const SLOT_ROOT_PORT_SHIFT: u32 = 16;
const SLOT_CONTEXT_ENTRIES_MASK: u32 = 0x1f;
const SLOT_ROOT_PORT_MASK: u32 = 0xff;
const SLOT_DEVICE_ADDRESS_MASK: u32 = 0xff;

const EP_TYPE_CONTROL: u32 = 4;
const EP_TYPE_BULK_OUT: u32 = 2;
const EP_TYPE_BULK_IN: u32 = 6;
const EP_TYPE_INTERRUPT_OUT: u32 = 3;
const EP_TYPE_INTERRUPT_IN: u32 = 7;
const EP_CERR_SHIFT: u32 = 1;
const EP_TYPE_SHIFT: u32 = 3;
const EP_MAX_PACKET_SHIFT: u32 = 16;
const EP_INTERVAL_SHIFT: u32 = 16;
const EP_DCS: u32 = 1;
const EP_STATE_MASK: u32 = 0x7;
const EP_STATE_DISABLED: u8 = 0;
const EP_STATE_RUNNING: u8 = 1;
const EP_STATE_HALTED: u8 = 2;
const EP_STATE_STOPPED: u8 = 3;
const EP_STATE_ERROR: u8 = 4;
const SLOT_STATE_SHIFT: u32 = 27;
const SLOT_STATE_MASK: u32 = 0x1f;
const SLOT_STATE_DISABLED: u8 = 0;

const SLOT_FLAG: u32 = 1 << 0;
const EP0_FLAG: u32 = 1 << 1;
const CRCR_ADDR_MASK: u64 = !0x3f;

const HALT_TIMEOUT_MS: u64 = 500;
const RESET_TIMEOUT_MS: u64 = 1000;
const HANDOFF_TIMEOUT_MS: u64 = 1000;
const COMMAND_TIMEOUT_MS: u64 = 500;
const CONTROL_TIMEOUT_MS: u64 = 1000;
const RECOVERY_TIMEOUT_MS: u64 = 250;
const BULK_TIMEOUT_MS: u64 = 2000;
const PORT_RESET_TIMEOUT_MS: u64 = 400;
const PORT_TRACE_STEP_MS: u64 = 10;
const PORT_SETTLE_MS: u64 = 50;
const PORT_POWER_MS: u64 = 100;
const PORT_POWER_OFF_MS: u64 = 50;
const PORT_RESUME_MS: u64 = 20;
const PORT_RESUME_TIMEOUT_MS: u64 = 100;
const PORT_RECONNECT_TIMEOUT_MS: u64 = 250;
const PORT_CONNECT_TIMEOUT_MS: u64 = 1000;
const PORT_SCAN_TOTAL_MS: u64 = 3_000;
const EVENT_POLL_MS: u64 = 1;
const EVENT_SPIN_US: u64 = 50;
const BULK_BUFFER_PAGES: usize = 16;
const BULK_BUFFER_BYTES: usize = BULK_BUFFER_PAGES * DMA_PAGE_BYTES;
const CRCR_ATTEMPTS: u32 = 3;
const CRCR_RETRY_MS: u64 = 2;
const PORT_ATTEMPTS: u8 = 2;
const XECP_MAX_RECORDS: usize = 32;

fn read_dword(address: usize) -> u32 {
    unsafe { read_volatile(address as *const u32) }
}

fn write_dword(address: usize, value: u32) {
    unsafe { write_volatile(address as *mut u32, value) }
}

fn read_qword(address: usize) -> u64 {
    unsafe { read_volatile(address as *const u64) }
}

fn write_qword(address: usize, value: u64) {
    write_dword(address, value as u32);
    write_dword(address + 4, (value >> 32) as u32);
}

fn spin_for(cycles: u64) {
    let deadline = timer::read_tsc().saturating_add(cycles);
    while timer::read_tsc() < deadline {
        core::hint::spin_loop();
    }
}

fn write_bytes(address: usize, data: &[u8]) {
    for (offset, byte) in data.iter().enumerate() {
        unsafe { write_volatile((address + offset) as *mut u8, *byte) };
    }
}

fn read_bytes(address: usize, out: &mut [u8]) {
    for (offset, byte) in out.iter_mut().enumerate() {
        *byte = unsafe { read_volatile((address + offset) as *const u8) };
    }
}

fn completion_error(code: u8) -> Option<UsbError> {
    match code {
        COMP_SUCCESS | COMP_SHORT_PACKET => None,
        COMP_STALL => Some(UsbError::Halted),
        COMP_NO_SLOTS | COMP_CONTEXT_STATE => Some(UsbError::NoAddress),
        _ => Some(UsbError::Transaction),
    }
}

fn completion_label(code: u8) -> &'static str {
    match code {
        COMP_SUCCESS => "success",
        COMP_USB_TRANSACTION => "USB Transaction Error",
        COMP_TRB => "TRB Error",
        COMP_STALL => "Stall Error",
        COMP_NO_SLOTS => "No Slots Available",
        COMP_SHORT_PACKET => "Short Packet",
        COMP_PARAMETER => "Parameter Error",
        COMP_CONTEXT_STATE => "Context State Error",
        _ => "error",
    }
}

fn setup_display(setup: SetupPacket) -> String {
    let raw = setup.encode();
    format!(
        "setup {:02x} {:02x} {:#06x} {:#06x} {:#06x}",
        raw[0],
        raw[1],
        u16::from_le_bytes([raw[2], raw[3]]),
        u16::from_le_bytes([raw[4], raw[5]]),
        u16::from_le_bytes([raw[6], raw[7]])
    )
}

fn error_label(error: UsbError) -> &'static str {
    match error {
        UsbError::Timeout => "timeout",
        UsbError::Halted => "halted",
        UsbError::Babble => "babble",
        UsbError::Transaction => "transaction",
        UsbError::Buffer => "buffer",
        UsbError::NoDevice => "no device",
        UsbError::NoAddress => "no address",
        UsbError::NoMemory => "no memory",
        UsbError::Unsupported => "unsupported",
    }
}

fn state_label(state: u8) -> &'static str {
    match state {
        EP_STATE_DISABLED => "Disabled",
        EP_STATE_RUNNING => "Running",
        EP_STATE_HALTED => "Halted",
        EP_STATE_STOPPED => "Stopped",
        EP_STATE_ERROR => "Error",
        _ => "Unknown",
    }
}

fn speed_value(speed: DeviceSpeed) -> u32 {
    match speed {
        DeviceSpeed::Full => SLOT_SPEED_FULL,
        DeviceSpeed::Low => SLOT_SPEED_LOW,
        DeviceSpeed::High => SLOT_SPEED_HIGH,
        DeviceSpeed::Super => SLOT_SPEED_SUPER,
    }
}

fn endpoint_id(address: u8) -> u8 {
    (address & 0x0f) * 2 + u8::from(address & 0x80 != 0)
}
fn endpoint_interval(speed: DeviceSpeed, interval: u8) -> u8 {
    match speed {
        DeviceSpeed::High | DeviceSpeed::Super => interval.clamp(1, 16) - 1,
        DeviceSpeed::Full | DeviceSpeed::Low => {
            let microframes = (interval.max(1) as u32) * 8;
            let exponent = 31 - microframes.leading_zeros();
            exponent.clamp(3, 10) as u8
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Trb {
    param: u64,
    status: u32,
    control: u32,
}

impl Trb {
    fn new(trb_type: u32, param: u64) -> Self {
        Self {
            param,
            status: 0,
            control: trb_type << TRB_TYPE_SHIFT,
        }
    }

    fn with(mut self, bits: u32) -> Self {
        self.control |= bits;
        self
    }

    fn cycle(mut self, cycle: bool) -> Self {
        if cycle {
            self.control |= TRB_CYCLE;
        } else {
            self.control &= !TRB_CYCLE;
        }
        self
    }

    fn link(target: usize, cycle: bool) -> Self {
        Self::new(TRB_LINK, target as u64)
            .with(TRB_TC)
            .cycle(cycle)
    }

    fn command(trb_type: u32, slot: u8, param: u64, extra: u32) -> Self {
        Self::new(trb_type, param).with(((slot as u32) << 24) | extra)
    }
}

struct TrbRing {
    mem: DmaMemory,
    enqueue: usize,
    cycle: bool,
}

impl TrbRing {
    fn new() -> Option<Self> {
        let ring = Self {
            mem: DmaMemory::new(1)?,
            enqueue: 0,
            cycle: true,
        };
        ring.write(RING_USABLE, Trb::link(ring.base(), ring.cycle));
        Some(ring)
    }

    fn base(&self) -> usize {
        self.mem.page(0)
    }

    fn write(&self, index: usize, trb: Trb) {
        let address = self.base() + index * TRB_SIZE;
        write_qword(address, trb.param);
        write_dword(address + 8, trb.status);
        write_dword(address + 12, trb.control);
    }

    fn push(&mut self, trb: Trb) -> usize {
        if self.enqueue >= RING_USABLE {
            self.write(RING_USABLE, Trb::link(self.base(), self.cycle));
            self.enqueue = 0;
            self.cycle = !self.cycle;
        }
        let index = self.enqueue;
        self.write(index, trb.cycle(self.cycle));
        self.enqueue += 1;
        self.base() + index * TRB_SIZE
    }

    fn next_dequeue(&mut self) -> (usize, bool) {
        if self.enqueue >= RING_USABLE {
            self.write(RING_USABLE, Trb::link(self.base(), self.cycle));
            self.enqueue = 0;
            self.cycle = !self.cycle;
        }
        (self.base() + self.enqueue * TRB_SIZE, self.cycle)
    }

    fn peek_dequeue(&self) -> (usize, bool) {
        if self.enqueue >= RING_USABLE {
            (self.base(), !self.cycle)
        } else {
            (self.base() + self.enqueue * TRB_SIZE, self.cycle)
        }
    }
}

#[derive(Clone, Copy)]
struct Event {
    pointer: u64,
    status: u32,
    control: u32,
}

impl Event {
    fn kind(self) -> u32 {
        (self.control >> TRB_TYPE_SHIFT) & 0x3f
    }

    fn completion(self) -> u8 {
        ((self.status >> 24) & 0xff) as u8
    }

    fn slot(self) -> u8 {
        ((self.control >> 24) & 0xff) as u8
    }

    fn endpoint(self) -> u8 {
        ((self.control >> 16) & 0x1f) as u8
    }

    fn residual(self) -> usize {
        (self.status & 0x00ff_ffff) as usize
    }

    fn pointer(self) -> u64 {
        self.pointer
    }
}

struct EventRing {
    segment: DmaMemory,
    erst: DmaMemory,
    dequeue: usize,
    cycle: bool,
}

impl EventRing {
    fn new() -> Option<Self> {
        Some(Self {
            segment: DmaMemory::new(1)?,
            erst: DmaMemory::new(1)?,
            dequeue: 0,
            cycle: true,
        })
    }

    fn segment_base(&self) -> usize {
        self.segment.page(0)
    }

    fn erst_base(&self) -> usize {
        self.erst.page(0)
    }

    fn prepare(&self) {
        let base = self.segment_base();
        write_qword(self.erst_base(), base as u64);
        write_dword(self.erst_base() + 8, EVENT_TRBS as u32);
        write_dword(self.erst_base() + 12, 0);
    }

    fn dequeue_address(&self) -> usize {
        self.segment_base() + self.dequeue * TRB_SIZE
    }

    fn pop(&mut self) -> Option<Event> {
        let address = self.dequeue_address();
        let control = read_dword(address + 12);
        if (control & TRB_CYCLE != 0) != self.cycle {
            return None;
        }
        let event = Event {
            pointer: read_qword(address),
            status: read_dword(address + 8),
            control,
        };
        self.dequeue += 1;
        if self.dequeue >= EVENT_TRBS {
            self.dequeue = 0;
            self.cycle = !self.cycle;
        }
        Some(event)
    }
}

struct Slot {
    id: u8,
    contexts: DmaMemory,
    ep0: TrbRing,
    slot_ctx: [u32; 4],
    entries: u8,
    ep0_mps: u16,
}

impl Slot {
    fn device_context(&self) -> usize {
        self.contexts.page(0)
    }

    fn input_context(&self) -> usize {
        self.contexts.page(1)
    }
}

struct InterruptState {
    outstanding: VecDeque<(u64, usize)>,
    ready: VecDeque<(usize, usize)>,
    desync: bool,
    desync_count: u32,
}

impl InterruptState {
    fn new() -> Self {
        Self {
            outstanding: VecDeque::with_capacity(INTERRUPT_TRBS),
            ready: VecDeque::with_capacity(INTERRUPT_TRBS),
            desync: false,
            desync_count: 0,
        }
    }
}

struct XhciPipe {
    pipe: Pipe,
    ring: TrbRing,
    slot: u8,
    dci: u8,
    interrupt: Option<InterruptState>,
}

struct PortProtocol {
    revision: u8,
    first: usize,
    count: usize,
}

impl PortProtocol {
    fn contains(&self, port: usize) -> bool {
        port >= self.first && port < self.first + self.count
    }

    fn last(&self) -> usize {
        self.first + self.count - 1
    }
}

struct ExtendedCapability {
    offset: usize,
    id: u8,
    value: u32,
}

struct ExtendedCapabilities<'a> {
    regs: &'a XhciRegs,
    offset: usize,
    records: usize,
}

impl<'a> ExtendedCapabilities<'a> {
    fn new(regs: &'a XhciRegs, hccparams1: u32) -> Self {
        Self {
            regs,
            offset: ((hccparams1 >> XHCI_XECP_SHIFT) & XHCI_XECP_MASK) as usize,
            records: 0,
        }
    }
}

impl Iterator for ExtendedCapabilities<'_> {
    type Item = ExtendedCapability;

    fn next(&mut self) -> Option<Self::Item> {
        if self.offset == 0 || self.records >= XECP_MAX_RECORDS {
            return None;
        }
        self.records += 1;
        let value = self.regs.read_cap32(self.offset * 4);
        let capability = ExtendedCapability {
            offset: self.offset,
            id: (value & 0xff) as u8,
            value,
        };
        let next = ((value >> XHCI_ECP_NEXT_SHIFT) & XHCI_ECP_NEXT_MASK) as usize;
        self.offset = if next == 0 { 0 } else { self.offset + next };
        Some(capability)
    }
}

fn read_protocols(regs: &XhciRegs, hccparams1: u32, port_count: u8) -> Vec<PortProtocol> {
    let mut protocols: Vec<PortProtocol> = Vec::new();
    let mut covered = 0;
    let mut records = 0;
    let mut last = 0;
    for capability in ExtendedCapabilities::new(regs, hccparams1) {
        records += 1;
        last = capability.offset * 4;
        if capability.id != XHCI_ECP_ID_SUPPORTED_PROTOCOL {
            continue;
        }
        let revision = ((capability.value >> XHCI_ECP_REVISION_MAJOR_SHIFT) & 0xff) as u8;
        let info = regs.read_cap32((capability.offset + XHCI_PROTOCOL_WORDS) * 4);
        let offset = (info & XHCI_PROTOCOL_PORT_OFFSET_MASK) as usize;
        let count = ((info >> XHCI_PROTOCOL_PORT_COUNT_SHIFT) & XHCI_PROTOCOL_PORT_COUNT_MASK)
            as usize;
        let speeds = (info >> XHCI_PROTOCOL_PSI_COUNT_SHIFT) & XHCI_PROTOCOL_PSI_COUNT_MASK;
        if offset == 0 || count == 0 || offset > port_count as usize {
            bootlog::log(&format!(
                "USB: xHCI supported protocol at {:#x}: invalid range, {} port(s) from {}\n",
                capability.offset * 4,
                count,
                offset
            ));
            continue;
        }
        let first = offset - 1;
        let count = count.min(port_count as usize - first);
        let next = ((capability.value >> XHCI_ECP_NEXT_SHIFT) & XHCI_ECP_NEXT_MASK) as usize;
        let next_offset = if next == 0 {
            0
        } else {
            (capability.offset + next) * 4
        };
        bootlog::log(&format!(
            "USB: xHCI supported protocol at {:#x}: {}, ports {}-{}, {} speed id(s), next {:#x}\n",
            capability.offset * 4,
            protocol_label(revision),
            first + 1,
            first + count,
            speeds,
            next_offset
        ));
        covered += count;
        protocols.push(PortProtocol {
            revision,
            first,
            count,
        });
    }
    bootlog::log(&format!(
        "USB: xHCI extended capabilities: {} record(s), last at {:#x}\n",
        records, last
    ));
    if protocols.is_empty() {
        bootlog::log("USB: xHCI supported protocols absent, falling back to PORTSC speed codes\n");
    } else if covered != port_count as usize {
        bootlog::log(&format!(
            "USB: xHCI supported protocols cover {} of {} port(s)\n",
            covered, port_count
        ));
    }
    protocols
}

pub struct XhciHost {
    regs: XhciRegs,
    max_slots: u8,
    port_count: u8,
    context_size: usize,
    dcbaa: DmaMemory,
    command: TrbRing,
    event: EventRing,
    data: DmaMemory,
    bulk: DmaMemory,
    scratchpads: Option<Scratchpads>,
    slots: Vec<Option<Slot>>,
    quarantine: Vec<Slot>,
    pipes: Vec<XhciPipe>,
    devices: Vec<UsbDevice>,
    events: Vec<Event>,
    claimed: Vec<bool>,
    attach_reported: Vec<bool>,
    failures: Vec<u8>,
    protocols: Vec<PortProtocol>,
    location: (u8, u8, u8),
    budget: Budget,
}

impl UsbHost for XhciHost {
    fn name(&self) -> &'static str {
        "xHCI"
    }

    fn location(&self) -> (u8, u8, u8) {
        self.location
    }

    fn summary(&self) -> String {
        let mut protocols = String::new();
        for protocol in &self.protocols {
            if !protocols.is_empty() {
                protocols.push_str(", ");
            }
            protocols.push_str(&format!(
                "{} {}-{}",
                protocol_label(protocol.revision),
                protocol.first + 1,
                protocol.last() + 1
            ));
        }
        if protocols.is_empty() {
            protocols.push_str("unknown");
        }
        let mut claimed = 0;
        let mut open = String::new();
        for port in 0..self.port_count as usize {
            if self.claimed[port] {
                claimed += 1;
                continue;
            }
            let status = self.regs.read_port32(port);
            if status & (XHCI_PORT_CCS | XHCI_PORT_PED) == 0 {
                continue;
            }
            if !open.is_empty() {
                open.push(' ');
            }
            open.push_str(&format!(
                "{}[{:#010x} pls={}]",
                port + 1,
                status,
                port_pls(status)
            ));
        }
        if open.is_empty() {
            open.push('-');
        }
        format!(
            "proto {} | claimed {} | open {}",
            protocols, claimed, open
        )
    }

    fn devices(&self) -> &[UsbDevice] {
        &self.devices
    }

    fn diagnostics(&self, emit: &mut dyn FnMut(&str)) {
        let mut ports = String::new();
        for port in 0..self.port_count as usize {
            let status = self.regs.read_port32(port);
            if status & (XHCI_PORT_CCS | XHCI_PORT_PED) == 0 && !self.claimed[port] {
                continue;
            }
            if !ports.is_empty() {
                ports.push(' ');
            }
            ports.push_str(&format!(
                "{}[{:#010x} pls={}{}{}]",
                port + 1,
                status,
                port_pls(status),
                if self.claimed[port] { " claimed" } else { "" },
                if self.attach_reported[port] { " reported" } else { "" }
            ));
        }
        emit(&format!("ports {}: {}", self.port_count, ports));
        let mut active = 0usize;
        for entry in self.pipes.iter().filter(|entry| entry.pipe.active) {
            active += 1;
            let (dequeue, cycle) = entry.ring.peek_dequeue();
            let kind = match entry.pipe.kind {
                PipeKind::Interrupt => "int",
                PipeKind::Bulk => "bulk",
            };
            let desync = entry
                .interrupt
                .as_ref()
                .map_or(0, |state| state.desync_count);
            emit(&format!(
                "pipe s{} dci{} {} addr {} ep {:#04x} ring {:#x} c{} desync {}",
                entry.slot,
                entry.dci,
                kind,
                entry.pipe.target.address,
                entry.pipe.endpoint,
                dequeue,
                cycle as u8,
                desync
            ));
        }
        emit(&format!("pipes active {} of {}", active, MAX_PIPES));
    }

    fn control_read(
        &mut self,
        target: UsbTarget,
        setup: SetupPacket,
        out: &mut [u8],
    ) -> Result<(), UsbError> {
        let transferred = self.control_transfer(target, setup, out.len(), true)?;
        read_bytes(self.data.page(0), &mut out[..transferred]);
        Ok(())
    }

    fn control_write(&mut self, target: UsbTarget, setup: SetupPacket) -> Result<(), UsbError> {
        self.control_transfer(target, setup, 0, false).map(|_| ())
    }

    fn control_write_data(
        &mut self,
        target: UsbTarget,
        setup: SetupPacket,
        data: &[u8],
    ) -> Result<(), UsbError> {
        if data.len() > DMA_PAGE_BYTES {
            return Err(UsbError::Buffer);
        }
        if data.is_empty() {
            return self.control_write(target, setup);
        }
        write_bytes(self.data.page(0), data);
        self.control_transfer(target, setup, data.len(), false)
            .map(|_| ())
    }

    fn open_interrupt(
        &mut self,
        target: UsbTarget,
        endpoint: u8,
        max_packet: u16,
        interval: u8,
    ) -> Option<u8> {
        if !self.pipes.iter().any(|entry| !entry.pipe.active) && self.pipes.len() >= MAX_PIPES {
            return None;
        }
        let slot = self.slot_id(target.address)?;
        let dci = endpoint_id(endpoint);
        let direction_in = endpoint & 0x80 != 0;
        let ep_type = if direction_in {
            EP_TYPE_INTERRUPT_IN
        } else {
            EP_TYPE_INTERRUPT_OUT
        };
        let interval_value = endpoint_interval(target.speed, interval);
        let ring = TrbRing::new()?;
        let dequeue = ring.base();
        if let Err(error) =
            self.configure_endpoint(target, dci, ep_type, max_packet, interval_value, dequeue)
        {
            bootlog::log(&format!(
                "USB: xHCI int open s{} dci{} failed {:?}\n",
                slot, dci, error
            ));
            return None;
        }
        bootlog::log(&format!(
            "USB: xHCI int open s{} ep={:#04x} dci{} mps={} interval={} ring={:#x}\n",
            slot, endpoint, dci, max_packet, interval, dequeue
        ));
        let pipe = Pipe {
            target,
            endpoint,
            max_packet,
            interval,
            kind: PipeKind::Interrupt,
            toggle: false,
            active: true,
        };
        let index = open_slot(
            &mut self.pipes,
            MAX_PIPES,
            |entry| !entry.pipe.active,
            XhciPipe {
                pipe,
                ring,
                slot,
                dci,
                interrupt: Some(InterruptState::new()),
            },
        )?;
        self.arm_interrupt_ring(index as usize);
        Some(index)
    }

    fn open_bulk(&mut self, target: UsbTarget, endpoint: u8, max_packet: u16) -> Option<u8> {
        if !self.pipes.iter().any(|entry| !entry.pipe.active) && self.pipes.len() >= MAX_PIPES {
            return None;
        }
        let slot = self.slot_id(target.address)?;
        let dci = endpoint_id(endpoint);
        let ep_type = if endpoint & 0x80 != 0 {
            EP_TYPE_BULK_IN
        } else {
            EP_TYPE_BULK_OUT
        };
        let ring = TrbRing::new()?;
        let dequeue = ring.base();
        if let Err(error) = self.configure_endpoint(target, dci, ep_type, max_packet, 0, dequeue) {
            bootlog::log(&format!(
                "USB: xHCI bulk open s{} dci{} failed {:?}\n",
                slot, dci, error
            ));
            return None;
        }
        bootlog::log(&format!(
            "USB: xHCI bulk open s{} ep={:#04x} dci{} mps={} ring={:#x}\n",
            slot, endpoint, dci, max_packet, dequeue
        ));
        let pipe = Pipe {
            target,
            endpoint,
            max_packet,
            interval: 0,
            kind: PipeKind::Bulk,
            toggle: false,
            active: true,
        };
        open_slot(
            &mut self.pipes,
            MAX_PIPES,
            |entry| !entry.pipe.active,
            XhciPipe {
                pipe,
                ring,
                slot,
                dci,
                interrupt: None,
            },
        )
    }

    fn close_pipe(&mut self, pipe: u8) {
        if let Some(entry) = self.pipes.get_mut(pipe as usize) {
            entry.pipe.active = false;
            entry.interrupt = None;
        }
    }

    fn interrupt_drain(
        &mut self,
        pipe: u8,
        _toggle: &mut bool,
        out: &mut [u8],
        visit: &mut dyn FnMut(&[u8]),
    ) -> Result<usize, UsbError> {
        let index = pipe as usize;
        if index >= self.pipes.len() || !self.pipes[index].pipe.active {
            return Err(UsbError::NoDevice);
        }
        if self.pipes[index].interrupt.is_none() {
            return Err(UsbError::Unsupported);
        }
        let length = self.interrupt_length(index);
        if out.len() < length {
            return Err(UsbError::Buffer);
        }
        self.drain_events();
        if self.pipes[index]
            .interrupt
            .as_ref()
            .map_or(false, |state| state.desync)
        {
            self.reset_interrupt(index)?;
        }
        let mut count = 0;
        loop {
            let Some((slot, transferred)) = self.pipes[index]
                .interrupt
                .as_mut()
                .and_then(|state| state.ready.pop_front())
            else {
                break;
            };
            let transferred = transferred.min(length);
            read_bytes(
                self.data.page(1) + Self::interrupt_offset(index, slot),
                &mut out[..transferred],
            );
            let pointer = self.arm_interrupt(index, slot, length);
            if let Some(state) = self.pipes[index].interrupt.as_mut() {
                state.outstanding.push_back((pointer, slot));
            }
            visit(&out[..transferred]);
            count += 1;
        }
        if count > 0 {
            let (slot_id, dci) = (self.pipes[index].slot, self.pipes[index].dci);
            self.doorbell(slot_id, dci as u32);
        }
        Ok(count)
    }

    fn bulk_out(&mut self, pipe: u8, data: &[u8]) -> Result<usize, UsbError> {
        if data.len() > BULK_BUFFER_BYTES {
            return Err(UsbError::Buffer);
        }
        if data.is_empty() {
            return Ok(0);
        }
        let buffer = self.bulk.page(0);
        write_bytes(buffer, data);
        self.bulk_transfer(pipe, data.len(), buffer)
    }

    fn bulk_in(&mut self, pipe: u8, out: &mut [u8]) -> Result<usize, UsbError> {
        if out.len() > BULK_BUFFER_BYTES {
            return Err(UsbError::Buffer);
        }
        if out.is_empty() {
            return Ok(0);
        }
        let buffer = self.bulk.page(0);
        let transferred = self.bulk_transfer(pipe, out.len(), buffer)?;
        read_bytes(buffer, &mut out[..transferred]);
        Ok(transferred)
    }

    fn abort_pipe(&mut self, pipe: u8) -> Result<(), UsbError> {
        self.recover_pipe(pipe)
    }

    fn reset_toggle(&mut self, pipe: u8) {
        let _ = self.recover_pipe(pipe);
    }

    fn set_budget(&mut self, budget: Budget) {
        self.budget = budget;
    }

    fn max_transfer(&self) -> usize {
        DMA_PAGE_BYTES
    }

    fn bulk_limit(&self) -> usize {
        BULK_BUFFER_BYTES
    }

    fn supports_split(&self) -> bool {
        true
    }

    fn sends_set_address(&self) -> bool {
        false
    }

    fn set_endpoint_zero_mps(&mut self, target: UsbTarget) -> Result<(), UsbError> {
        let index = target.address as usize;
        let (input, slot_id, current) = {
            let slot = self
                .slots
                .get(index)
                .and_then(|entry| entry.as_ref())
                .ok_or(UsbError::NoDevice)?;
            (slot.input_context(), slot.id, slot.ep0_mps)
        };
        if current == target.max_packet {
            return Ok(());
        }
        let endpoint = input + 2 * self.context_size;
        let info = read_dword(endpoint + 4) & 0x0000_ffff;
        write_dword(
            endpoint + 4,
            info | ((target.max_packet as u32) << EP_MAX_PACKET_SHIFT),
        );
        write_dword(input, 0);
        write_dword(input + 4, EP0_FLAG);
        self.execute_command(
            "evaluate context",
            Trb::command(TRB_EVALUATE_CONTEXT, slot_id, input as u64, 0),
        )?;
        if let Some(slot) = self.slots[index].as_mut() {
            slot.ep0_mps = target.max_packet;
        }
        Ok(())
    }

    fn allocate_address(&mut self, placement: DevicePlacement) -> Result<u8, UsbError> {
        let contexts = DmaMemory::new(2).ok_or(UsbError::NoMemory)?;
        let ep0 = TrbRing::new().ok_or(UsbError::NoMemory)?;
        let slot_id = self.enable_slot()?;
        if slot_id as usize >= self.slots.len() {
            bootlog::log(&format!(
                "USB: xHCI slot {} exceeds configured {} slot(s)\n",
                slot_id, self.max_slots
            ));
            let _ = self.release_slot(slot_id);
            return Err(UsbError::NoAddress);
        }
        let route_string = placement
            .route
            .map(|route| route.path.encode())
            .unwrap_or(0);
        let mut slot_ctx = [0u32; 4];
        slot_ctx[0] = route_string
            | (speed_value(placement.speed) << 20)
            | ((1 as u32) << SLOT_CONTEXT_ENTRIES_SHIFT);
        slot_ctx[1] = (placement.root_port as u32) << SLOT_ROOT_PORT_SHIFT;
        if let Some(tt) = placement.route.and_then(|route| route.tt) {
            slot_ctx[2] = tt.hub_address as u32 | ((tt.port as u32) << 8);
        }
        slot_ctx[3] = slot_id as u32;
        let slot = Slot {
            id: slot_id,
            contexts,
            ep0,
            slot_ctx,
            entries: 1,
            ep0_mps: placement.speed.initial_packet_size(),
        };
        self.write_dcbaa(slot_id, slot.device_context());
        if let Err(error) = self.address_device(&slot) {
            let _ = self.release_slot(slot_id);
            return Err(error);
        }
        self.slots[slot_id as usize] = Some(slot);
        Ok(slot_id)
    }

    fn register(&mut self, device: UsbDevice) {
        super::log_device(self, &device);
        self.devices.push(device);
    }

    fn drop_address(&mut self, address: u8) {
        self.teardown_slot(address);
    }

    fn rescan_ports(&mut self, progress: &mut dyn FnMut()) {
        self.scan_ports(false, progress);
    }

    fn poll_ports(&mut self, visit: &mut dyn FnMut(PortEvent)) {
        for port in 0..self.port_count as usize {
            let connected = self.regs.read_port32(port) & XHCI_PORT_CCS != 0;
            let claimed = self.claimed[port];
            if connected {
                if !claimed && !self.attach_reported[port] {
                    self.attach_reported[port] = true;
                    visit(PortEvent::Attached {
                        location: PortLocation::root(port as u8 + 1),
                    });
                }
            } else {
                self.attach_reported[port] = false;
                if claimed {
                    visit(PortEvent::Removed {
                        location: PortLocation::root(port as u8 + 1),
                    });
                }
            }
            if claimed {
                self.attach_reported[port] = false;
            }
        }
        hub::poll(self, visit);
    }

    fn root_port_connected(&self, root_port: u8) -> bool {
        let port = root_port.saturating_sub(1) as usize;
        port < self.port_count as usize && self.regs.read_port32(port) & XHCI_PORT_CCS != 0
    }

    fn release_port(&mut self, location: PortLocation) -> Vec<DeviceKey> {
        if location.is_root() {
            let port = location.root_port.saturating_sub(1) as usize;
            if port < self.claimed.len() {
                self.claimed[port] = false;
                self.failures[port] = 0;
            }
        }
        let released: Vec<UsbDevice> = self
            .devices
            .iter()
            .copied()
            .filter(|device| {
                device.root_port == location.root_port
                    && location.path.is_prefix_of(device.path())
            })
            .collect();
        if released.is_empty() {
            return Vec::new();
        }
        let addresses: Vec<u8> = released.iter().map(|device| device.address).collect();
        let mut freed: Vec<u8> = Vec::new();
        for address in &addresses {
            if self.teardown_slot(*address) {
                freed.push(*address);
            }
        }
        for entry in self.pipes.iter_mut() {
            if freed.contains(&entry.pipe.target.address) {
                entry.pipe.active = false;
                entry.interrupt = None;
            }
        }
        self.devices.retain(|device| {
            !(device.root_port == location.root_port
                && location.path.is_prefix_of(device.path()))
        });
        released
            .iter()
            .map(|device| DeviceKey::new(self.location, device))
            .collect()
    }
}

impl XhciHost {
    fn wait_for<F: FnMut() -> bool + core::marker::Unpin>(
        &self,
        timeout_ms: u64,
        mut check: F,
    ) -> bool {
        block_on(wait_until(timeout_ms, move || {
            if check() {
                Some(true)
            } else {
                None
            }
        }))
    }

    fn write_dcbaa(&self, slot: u8, address: usize) {
        write_qword(self.dcbaa.page(0) + slot as usize * 8, address as u64);
    }

    fn release_slot(&mut self, slot: u8) -> bool {
        match self.execute_command("disable slot", Trb::command(TRB_DISABLE_SLOT, slot, 0, 0)) {
            Ok(event) => {
                bootlog::log(&format!(
                    "USB: xHCI disable slot {}: ok, completion {}\n",
                    slot,
                    event.completion()
                ));
                self.write_dcbaa(slot, 0);
                true
            }
            Err(error) => {
                bootlog::log(&format!(
                    "USB: xHCI disable slot {}: failed {:?}\n",
                    slot, error
                ));
                false
            }
        }
    }

    fn teardown_slot(&mut self, address: u8) -> bool {
        let state = self.slot_state(address as usize);
        let Some(slot) = self
            .slots
            .get_mut(address as usize)
            .and_then(|entry| entry.take())
        else {
            return false;
        };
        bootlog::log(&format!(
            "USB: xHCI slot {}: release ctx {:#x}, ep0 {:#x}, state {:?}\n",
            address,
            slot.device_context(),
            slot.ep0.base(),
            state
        ));
        let disabled = match state {
            Some(SLOT_STATE_DISABLED) => {
                self.write_dcbaa(address, 0);
                true
            }
            _ => self.release_slot(address),
        };
        if disabled {
            drop(slot);
        } else {
            bootlog::log(&format!(
                "USB: xHCI slot {}: disable failed, memory quarantined ({} held)\n",
                address,
                self.quarantine.len() + 1
            ));
            self.quarantine.push(slot);
        }
        disabled
    }

    fn acknowledge_event(&self) {
        let address = self.event.dequeue_address() as u64 | XHCI_ERDP_EHB as u64;
        self.regs.write_rt64(XHCI_RT_ERDP, address);
    }

    fn doorbell(&self, slot: u8, value: u32) {
        fence(Ordering::SeqCst);
        self.regs.ring_doorbell(slot, value);
    }

    fn drain_events(&mut self) {
        let status = self.regs.read_op32(XHCI_OP_USBSTS);
        let sticky = status & XHCI_STS_CLEAR;
        if sticky != 0 {
            self.regs.write_op32(XHCI_OP_USBSTS, sticky);
        }
        while let Some(event) = self.event.pop() {
            self.acknowledge_event();
            if event.kind() == TRB_TRANSFER_EVENT && self.route_interrupt(event) {
                continue;
            }
            if event.kind() == TRB_TRANSFER_EVENT || event.kind() == TRB_COMMAND_COMPLETION {
                if self.events.len() < EVENT_QUEUE_LIMIT {
                    self.events.push(event);
                }
            }
        }
    }

    fn route_interrupt(&mut self, event: Event) -> bool {
        let Some(index) = self.pipes.iter().position(|entry| {
            entry.pipe.active
                && entry.pipe.kind == PipeKind::Interrupt
                && entry.slot == event.slot()
                && entry.dci == event.endpoint()
        }) else {
            return false;
        };
        let length = self.interrupt_length(index);
        let routed = {
            let Some(state) = self.pipes[index].interrupt.as_mut() else {
                return false;
            };
            if state.desync {
                return true;
            }
            match state
                .outstanding
                .iter()
                .position(|(pointer, _)| *pointer == event.pointer())
            {
                Some(position) => {
                    let (_, slot) = state.outstanding.remove(position).unwrap();
                    match transfer_result(event, length) {
                        Ok(transferred) => {
                            state.ready.push_back((slot, transferred));
                            true
                        }
                        Err(_) => false,
                    }
                }
                None => false,
            }
        };
        if !routed {
            let mut report = None;
            if let Some(state) = self.pipes[index].interrupt.as_mut() {
                state.ready.clear();
                state.outstanding.clear();
                state.desync = true;
                state.desync_count = state.desync_count.saturating_add(1);
                if state.desync_count <= DESYNC_LOG_LIMIT
                    || state.desync_count % DESYNC_LOG_PERIOD == 0
                {
                    report = Some(state.desync_count);
                }
            }
            if let Some(count) = report {
                let (slot, dci) = (self.pipes[index].slot, self.pipes[index].dci);
                bootlog::log(&format!(
                    "USB: int s{} dci{} desync trb {:#x} (#{})\n",
                    slot,
                    dci,
                    event.pointer(),
                    count
                ));
            }
        }
        true
    }

    fn interrupt_length(&self, index: usize) -> usize {
        (self.pipes[index].pipe.max_packet as usize).clamp(1, INTERRUPT_SLOT_BYTES)
    }

    fn interrupt_offset(index: usize, slot: usize) -> usize {
        index * INTERRUPT_TRBS * INTERRUPT_SLOT_BYTES + slot * INTERRUPT_SLOT_BYTES
    }

    fn arm_interrupt(&mut self, index: usize, slot: usize, length: usize) -> u64 {
        let trb = Trb {
            param: (self.data.page(1) + Self::interrupt_offset(index, slot)) as u64,
            status: length as u32,
            control: (TRB_NORMAL << TRB_TYPE_SHIFT) | TRB_IOC,
        };
        self.pipes[index].ring.push(trb) as u64
    }

    fn arm_interrupt_ring(&mut self, index: usize) {
        let length = self.interrupt_length(index);
        let mut armed = Vec::with_capacity(INTERRUPT_TRBS);
        for slot in 0..INTERRUPT_TRBS {
            let pointer = self.arm_interrupt(index, slot, length);
            armed.push((pointer, slot));
        }
        if let Some(state) = self.pipes[index].interrupt.as_mut() {
            state.outstanding = VecDeque::from(armed);
        }
        let (slot_id, dci) = (self.pipes[index].slot, self.pipes[index].dci);
        self.doorbell(slot_id, dci as u32);
    }

    fn reset_interrupt(&mut self, index: usize) -> Result<(), UsbError> {
        self.recover_pipe(index as u8)
    }

    fn take_event<F: Fn(&Event) -> bool>(
        &mut self,
        timeout_ms: u64,
        matches: F,
    ) -> Result<Event, UsbError> {
        let ticking = timer::is_ticking();
        let deadline = timer::deadline_ms(timeout_ms.max(10));
        let spin_cycles = timer::tsc_hz().map_or(0, |hz| hz / 1_000_000 * EVENT_SPIN_US);
        let mut spins = 0u64;
        loop {
            self.drain_events();
            if let Some(position) = self.events.iter().position(&matches) {
                return Ok(self.events.remove(position));
            }
            if ticking {
                if timer::timeout_elapsed(deadline) {
                    return Err(UsbError::Timeout);
                }
                if spin_cycles == 0 {
                    delay_ms(EVENT_POLL_MS);
                } else {
                    spin_for(spin_cycles);
                }
            } else {
                spins = spins.saturating_add(1);
                if spins >= timer::FALLBACK_SPINS {
                    return Err(UsbError::Timeout);
                }
                core::hint::spin_loop();
            }
        }
    }

    fn take_transfer_events_at(
        &mut self,
        slot: u8,
        endpoint: u8,
        pointers: &[u64],
        timeout_ms: u64,
    ) -> Result<Event, UsbError> {
        self.take_event(timeout_ms, |event| {
            event.kind() == TRB_TRANSFER_EVENT
                && event.slot() == slot
                && event.endpoint() == endpoint
                && pointers.contains(&event.pointer())
        })
    }

    fn purge_transfers(&mut self, slot: u8, endpoint: u8) {
        self.events.retain(|event| {
            !(event.kind() == TRB_TRANSFER_EVENT
                && event.slot() == slot
                && event.endpoint() == endpoint)
        });
    }

    fn execute_command(&mut self, name: &'static str, trb: Trb) -> Result<Event, UsbError> {
        self.execute_command_within(name, trb, COMMAND_TIMEOUT_MS)
    }

    fn execute_command_within(
        &mut self,
        name: &'static str,
        trb: Trb,
        timeout_ms: u64,
    ) -> Result<Event, UsbError> {
        fence(Ordering::SeqCst);
        let address = self.command.push(trb);
        self.doorbell(0, 0);
        let event = match self.take_event(timeout_ms, |event| {
            event.kind() == TRB_COMMAND_COMPLETION && event.pointer() == address as u64
        }) {
            Ok(event) => event,
            Err(error) => {
                bootlog::log(&format!(
                    "USB: xHCI command {}: no completion ({:?}), USBSTS {:#010x}, CRCR {:#018x}, DCBAAP {:#018x}\n",
                    name,
                    error,
                    self.regs.read_op32(XHCI_OP_USBSTS),
                    self.regs.read_op64(XHCI_OP_CRCR),
                    self.regs.read_op64(XHCI_OP_DCBAAP)
                ));
                return Err(error);
            }
        };
        if let Some(error) = completion_error(event.completion()) {
            bootlog::log(&format!(
                "USB: xHCI command {}: completion {} ({}) failed, slot {}, USBSTS {:#010x}\n",
                name,
                event.completion(),
                completion_label(event.completion()),
                event.slot(),
                self.regs.read_op32(XHCI_OP_USBSTS)
            ));
            return Err(error);
        }
        Ok(event)
    }

    fn enable_slot(&mut self) -> Result<u8, UsbError> {
        let event = self.execute_command("enable slot", Trb::command(TRB_ENABLE_SLOT, 0, 0, 0))?;
        if event.slot() == 0 {
            bootlog::log(&format!(
                "USB: xHCI enable slot returned slot 0, USBSTS {:#010x}\n",
                self.regs.read_op32(XHCI_OP_USBSTS)
            ));
            return Err(UsbError::NoAddress);
        }
        Ok(event.slot())
    }

    fn address_device(&mut self, slot: &Slot) -> Result<(), UsbError> {
        let input = slot.input_context();
        let context_size = self.context_size;
        let mut slot_ctx = slot.slot_ctx;
        slot_ctx[3] &= !SLOT_DEVICE_ADDRESS_MASK;
        write_dword(input, 0);
        write_dword(input + 4, SLOT_FLAG | EP0_FLAG);
        for (index, value) in slot_ctx.iter().enumerate() {
            write_dword(input + context_size + index * 4, *value);
        }
        let endpoint = input + 2 * context_size;
        write_dword(endpoint, 0);
        let info = (EP_TYPE_CONTROL << EP_TYPE_SHIFT)
            | (3 << EP_CERR_SHIFT)
            | ((slot.ep0_mps as u32) << EP_MAX_PACKET_SHIFT);
        write_dword(endpoint + 4, info);
        write_qword(endpoint + 8, slot.ep0.base() as u64 | EP_DCS as u64);
        write_dword(endpoint + 16, 8);
        bootlog::log(&format!(
            "USB: xHCI address device slot {}: add {:#x}, ctx {}, port {}, slot {:#010x} {:#010x} {:#010x} {:#010x}, ep0 {} {:#010x}, ring {:#x}\n",
            slot.id,
            SLOT_FLAG | EP0_FLAG,
            context_size,
            (slot_ctx[1] >> SLOT_ROOT_PORT_SHIFT) & SLOT_ROOT_PORT_MASK,
            slot_ctx[0],
            slot_ctx[1],
            slot_ctx[2],
            slot_ctx[3],
            slot.ep0_mps,
            info,
            slot.ep0.base()
        ));
        self.execute_command(
            "address device",
            Trb::command(TRB_ADDRESS_DEVICE, slot.id, input as u64, 0),
        )
        .map(|_| ())
    }

    fn configure_endpoint(
        &mut self,
        target: UsbTarget,
        dci: u8,
        ep_type: u32,
        max_packet: u16,
        interval: u8,
        dequeue: usize,
    ) -> Result<(), UsbError> {
        let index = target.address as usize;
        let (input, context_size, slot_id, mut slot_ctx, entries) = {
            let slot = self
                .slots
                .get(index)
                .and_then(|entry| entry.as_ref())
                .ok_or(UsbError::NoDevice)?;
            (
                slot.input_context(),
                self.context_size,
                slot.id,
                slot.slot_ctx,
                slot.entries,
            )
        };
        let entries = entries.max(dci);
        slot_ctx[0] = (slot_ctx[0] & !(SLOT_CONTEXT_ENTRIES_MASK << SLOT_CONTEXT_ENTRIES_SHIFT))
            | ((entries as u32) << SLOT_CONTEXT_ENTRIES_SHIFT);
        write_dword(input, 0);
        write_dword(input + 4, SLOT_FLAG | (1 << dci));
        for (word, value) in slot_ctx.iter().enumerate() {
            write_dword(input + context_size + word * 4, *value);
        }
        let endpoint = input + (dci as usize + 1) * context_size;
        write_dword(endpoint, (interval as u32) << EP_INTERVAL_SHIFT);
        write_dword(
            endpoint + 4,
            (ep_type << EP_TYPE_SHIFT)
                | (3 << EP_CERR_SHIFT)
                | ((max_packet as u32) << EP_MAX_PACKET_SHIFT),
        );
        write_qword(endpoint + 8, dequeue as u64 | EP_DCS as u64);
        write_dword(endpoint + 16, 0);
        self.execute_command(
            "configure endpoint",
            Trb::command(TRB_CONFIGURE_ENDPOINT, slot_id, input as u64, 0),
        )?;
        if let Some(slot) = self.slots[index].as_mut() {
            slot.entries = entries;
            slot.slot_ctx = slot_ctx;
        }
        Ok(())
    }

    fn control_transfer(
        &mut self,
        target: UsbTarget,
        setup: SetupPacket,
        length: usize,
        direction_in: bool,
    ) -> Result<usize, UsbError> {
        match self.control_transfer_once(target, setup, length, direction_in) {
            Ok(transferred) => Ok(transferred),
            Err(error @ (UsbError::Transaction | UsbError::Timeout)) => {
                bootlog::log(&format!(
                    "USB: xHCI control transfer lost ({:?}), {}, recovering endpoint\n",
                    error,
                    setup_display(setup)
                ));
                self.recover_control_endpoint(target)?;
                self.control_transfer_once(target, setup, length, direction_in)
            }
            Err(error) => Err(error),
        }
    }

    fn recover_control_endpoint(&mut self, target: UsbTarget) -> Result<(), UsbError> {
        let index = target.address as usize;
        match self.slot_state(index) {
            None | Some(SLOT_STATE_DISABLED) => {
                self.drop_address(target.address);
                return Err(UsbError::NoDevice);
            }
            Some(_) => {}
        }
        let (slot_id, dequeue, cycle) = {
            let slot = self
                .slots
                .get_mut(index)
                .and_then(|entry| entry.as_mut())
                .ok_or(UsbError::NoDevice)?;
            let (dequeue, cycle) = slot.ep0.next_dequeue();
            (slot.id, dequeue, cycle)
        };
        let result = self.recover_endpoint(index, slot_id, 1, dequeue, cycle);
        if result.is_err() {
            self.drop_address(target.address);
        }
        result
    }

    fn recover_pipe(&mut self, pipe: u8) -> Result<(), UsbError> {
        let index = pipe as usize;
        let (address, slot_id, dci, dequeue, cycle, is_interrupt) = {
            let entry = self.pipes.get_mut(index).ok_or(UsbError::NoDevice)?;
            if !entry.pipe.active {
                return Err(UsbError::NoDevice);
            }
            let slot_id = entry.slot;
            let (dequeue, cycle) = entry.ring.next_dequeue();
            (
                entry.pipe.target.address,
                slot_id,
                entry.dci,
                dequeue,
                cycle,
                entry.interrupt.is_some(),
            )
        };
        self.purge_transfers(slot_id, dci);
        self.recover_endpoint(address as usize, slot_id, dci, dequeue, cycle)?;
        if is_interrupt {
            if let Some(state) = self.pipes[index].interrupt.as_mut() {
                state.ready.clear();
                state.outstanding.clear();
                state.desync = false;
            }
            self.arm_interrupt_ring(index);
        }
        Ok(())
    }

    fn recover_endpoint(
        &mut self,
        index: usize,
        slot_id: u8,
        dci: u8,
        dequeue: usize,
        cycle: bool,
    ) -> Result<(), UsbError> {
        let start = self.endpoint_state(index, dci).unwrap_or(EP_STATE_ERROR);
        if start == EP_STATE_RUNNING {
            match self.stop_endpoint(slot_id, dci) {
                Ok(()) => {
                    self.drain_events();
                    self.purge_transfers(slot_id, dci);
                }
                Err(UsbError::NoAddress) => {}
                Err(error) => {
                    self.log_recovery_failure(
                        index,
                        slot_id,
                        dci,
                        "stop endpoint",
                        start,
                        dequeue,
                        cycle,
                        error,
                    );
                    return Err(error);
                }
            }
        }
        let state = self.endpoint_state(index, dci).unwrap_or(EP_STATE_ERROR);
        if state == EP_STATE_HALTED {
            if let Err(error) = self.reset_endpoint(slot_id, dci) {
                self.log_recovery_failure(
                    index,
                    slot_id,
                    dci,
                    "reset endpoint",
                    start,
                    dequeue,
                    cycle,
                    error,
                );
                return Err(error);
            }
        } else if state != EP_STATE_STOPPED {
            let error = UsbError::NoDevice;
            self.log_recovery_failure(
                index,
                slot_id,
                dci,
                "endpoint state",
                start,
                dequeue,
                cycle,
                error,
            );
            return Err(error);
        }
        match self.set_dequeue(slot_id, dci, dequeue, cycle) {
            Ok(()) => {
                self.drain_events();
                self.purge_transfers(slot_id, dci);
                let after = self.endpoint_state(index, dci).unwrap_or(EP_STATE_ERROR);
                bootlog::log(&format!(
                    "USB: xHCI recovered s{} dci{} {} -> {}, deq {:#x}, cycle {}\n",
                    slot_id,
                    dci,
                    state_label(start),
                    state_label(after),
                    dequeue,
                    cycle as u8
                ));
                Ok(())
            }
            Err(error) => {
                self.log_recovery_failure(
                    index,
                    slot_id,
                    dci,
                    "set dequeue",
                    start,
                    dequeue,
                    cycle,
                    error,
                );
                Err(error)
            }
        }
    }

    fn stop_endpoint(&mut self, slot_id: u8, dci: u8) -> Result<(), UsbError> {
        self.execute_command_within(
            "stop endpoint",
            Trb::command(
                TRB_STOP_ENDPOINT,
                slot_id,
                0,
                (dci as u32) << TRB_EP_INDEX_SHIFT,
            ),
            RECOVERY_TIMEOUT_MS,
        )
        .map(|_| ())
    }

    fn reset_endpoint(&mut self, slot_id: u8, dci: u8) -> Result<(), UsbError> {
        self.execute_command_within(
            "reset endpoint",
            Trb::command(
                TRB_RESET_ENDPOINT,
                slot_id,
                0,
                (dci as u32) << TRB_EP_INDEX_SHIFT,
            ),
            RECOVERY_TIMEOUT_MS,
        )
        .map(|_| ())
    }

    fn set_dequeue(
        &mut self,
        slot_id: u8,
        dci: u8,
        dequeue: usize,
        cycle: bool,
    ) -> Result<(), UsbError> {
        self.execute_command_within(
            "set dequeue",
            Trb::command(
                TRB_SET_DEQUEUE,
                slot_id,
                dequeue as u64 | u64::from(cycle),
                (dci as u32) << TRB_EP_INDEX_SHIFT,
            ),
            RECOVERY_TIMEOUT_MS,
        )
        .map(|_| ())
    }

    fn log_recovery_failure(
        &self,
        index: usize,
        slot_id: u8,
        dci: u8,
        step: &'static str,
        before: u8,
        dequeue: usize,
        cycle: bool,
        error: UsbError,
    ) {
        let after = self.endpoint_state(index, dci).unwrap_or(EP_STATE_ERROR);
        bootlog::log(&format!(
            "USB: recovery failed s{} dci{} step={} ep={}->{} deq={:#x} cycle={} {}\n",
            slot_id,
            dci,
            step,
            state_label(before),
            state_label(after),
            dequeue,
            cycle as u8,
            error_label(error)
        ));
    }

    fn slot_id(&self, address: u8) -> Option<u8> {
        let slot = self.slots.get(address as usize)?.as_ref()?;
        Some(slot.id)
    }

    fn endpoint_dequeue(&self, index: usize, dci: u8) -> Option<u64> {
        let slot = self.slots.get(index)?.as_ref()?;
        let offset = slot.device_context() + dci as usize * self.context_size + 8;
        Some(read_qword(offset))
    }

    fn slot_state(&self, index: usize) -> Option<u8> {
        let slot = self.slots.get(index)?.as_ref()?;
        let value = read_dword(slot.device_context() + 12);
        Some(((value >> SLOT_STATE_SHIFT) & SLOT_STATE_MASK) as u8)
    }

    fn endpoint_state(&self, index: usize, dci: u8) -> Option<u8> {
        let slot = self.slots.get(index)?.as_ref()?;
        let offset = slot.device_context() + dci as usize * self.context_size;
        Some((read_dword(offset) & EP_STATE_MASK) as u8)
    }

    fn control_transfer_once(
        &mut self,
        target: UsbTarget,
        setup: SetupPacket,
        length: usize,
        direction_in: bool,
    ) -> Result<usize, UsbError> {
        if length > DMA_PAGE_BYTES {
            return Err(UsbError::Buffer);
        }
        let index = target.address as usize;
        let slot_id = {
            let slot = self
                .slots
                .get(index)
                .and_then(|entry| entry.as_ref())
                .ok_or(UsbError::NoDevice)?;
            slot.id
        };
        let request_type = setup.encode()[0];
        let transfer_type = if length == 0 {
            0
        } else if request_type & 0x80 != 0 {
            3
        } else {
            2
        };
        let setup_trb = Trb {
            param: u64::from_le_bytes(setup.encode()),
            status: 8,
            control: (TRB_SETUP << TRB_TYPE_SHIFT)
                | TRB_IDT
                | (transfer_type << TRB_TRT_SHIFT),
        };
        let offset = self.data.page(0);
        let mut trbs = [Trb::default(); 3];
        let mut count = 0;
        trbs[count] = setup_trb;
        count += 1;
        if length > 0 {
            let mut data = Trb::new(TRB_DATA, offset as u64);
            data.status = length as u32;
            if direction_in {
                data = data.with(TRB_DIR_IN);
            }
            trbs[count] = data;
            count += 1;
        }
        let mut status = Trb::new(TRB_STATUS, 0).with(TRB_IOC);
        if !direction_in || length == 0 {
            status = status.with(TRB_DIR_IN);
        }
        trbs[count] = status;
        count += 1;

        let mut pushed = [0u64; 3];
        for (slot_index, trb) in trbs.iter().take(count).enumerate() {
            if let Some(slot) = self.slots[index].as_mut() {
                pushed[slot_index] = slot.ep0.push(*trb) as u64;
            }
        }
        let pointers = &pushed[..count];
        self.doorbell(slot_id, 1);
        let timeout = self.budget.control_timeout_ms(CONTROL_TIMEOUT_MS);
        let event = match self.take_transfer_events_at(slot_id, 1, pointers, timeout) {
            Ok(event) => event,
            Err(error) => {
                self.purge_transfers(slot_id, 1);
                self.log_transfer_failure(
                    slot_id,
                    1,
                    pointers[count - 1],
                    &format!("no completion ({:?}), {}", error, setup_display(setup)),
                );
                return Err(error);
            }
        };
        if let Some(error) = completion_error(event.completion()) {
            let stage = match pointers.iter().position(|pointer| *pointer == event.pointer()) {
                Some(0) => "setup",
                Some(1) if length > 0 => "data",
                _ => "status",
            };
            self.log_transfer_failure(
                slot_id,
                1,
                event.pointer(),
                &format!(
                    "{} stage, completion {} ({}), residual {} of {}, {}",
                    stage,
                    event.completion(),
                    completion_label(event.completion()),
                    event.residual(),
                    length,
                    setup_display(setup)
                ),
            );
            return Err(error);
        }
        transfer_result(event, length)
    }

    fn log_transfer_failure(&self, slot_id: u8, dci: u8, trb_ptr: u64, detail: &str) {
        let port = self
            .slots
            .get(slot_id as usize)
            .and_then(|entry| entry.as_ref())
            .map(|slot| {
                ((slot.slot_ctx[1] >> SLOT_ROOT_PORT_SHIFT) & SLOT_ROOT_PORT_MASK) as usize
            })
            .unwrap_or(0);
        let status = if port > 0 && port <= self.port_count as usize {
            self.regs.read_port32(port - 1)
        } else {
            0
        };
        bootlog::log(&format!(
            "USB: xHCI transfer failed: slot {} ep {}, trb {:#018x}, {}, PORTSC {:#010x} ({}), USBSTS {:#010x}, up {} ms\n",
            slot_id,
            dci,
            trb_ptr,
            detail,
            status,
            port_state(status),
            self.regs.read_op32(XHCI_OP_USBSTS),
            timer::uptime_ms()
        ));
    }

    fn submit(&mut self, index: usize, length: usize, buffer: usize) -> Result<u64, UsbError> {
        let (slot, dci) = {
            let entry = self.pipes.get(index).ok_or(UsbError::NoDevice)?;
            if !entry.pipe.active {
                return Err(UsbError::NoDevice);
            }
            (entry.slot, entry.dci)
        };
        let trb = Trb {
            param: buffer as u64,
            status: length as u32,
            control: (TRB_NORMAL << TRB_TYPE_SHIFT) | TRB_IOC,
        };
        let pointer = self.pipes[index].ring.push(trb) as u64;
        self.doorbell(slot, dci as u32);
        Ok(pointer)
    }

    fn bulk_transfer(&mut self, pipe: u8, length: usize, buffer: usize) -> Result<usize, UsbError> {
        let index = pipe as usize;
        let (slot, dci, address, endpoint) = {
            let entry = self.pipes.get(index).ok_or(UsbError::NoDevice)?;
            if !entry.pipe.active {
                return Err(UsbError::NoDevice);
            }
            (
                entry.slot,
                entry.dci,
                entry.pipe.target.address as usize,
                entry.pipe.endpoint,
            )
        };
        if matches!(self.endpoint_state(address, dci), Some(EP_STATE_HALTED)) {
            bootlog::log(&format!(
                "USB: bulk resubmit s{} ep={:#04x} dci{}: endpoint not running, recovering\n",
                slot, endpoint, dci
            ));
            self.recover_pipe(pipe)?;
        }
        let timeout = self
            .budget
            .transfer_timeout_ms(BULK_TIMEOUT_MS, BULK_TIMEOUT_MS);
        let pointer = self.submit(index, length, buffer)?;
        match self.take_transfer_events_at(slot, dci, &[pointer], timeout) {
            Ok(event) => {
                if completion_error(event.completion()).is_some() {
                    self.log_transfer_failure(
                        slot,
                        dci,
                        event.pointer(),
                        &format!(
                            "bulk completion {} ({}), residual {} of {}",
                            event.completion(),
                            completion_label(event.completion()),
                            event.residual(),
                            length
                        ),
                    );
                }
                transfer_result(event, length)
            }
            Err(error) => {
                if let Some(event) = self.late_transfer_event(slot, dci, pointer) {
                    bootlog::log(&format!(
                        "USB: bulk late completion s{} ep={:#04x} dci{} code={}\n",
                        slot,
                        endpoint,
                        dci,
                        event.completion()
                    ));
                    return transfer_result(event, length);
                }
                self.log_bulk_failure(index, slot, pointer, timeout, error);
                self.purge_transfers(slot, dci);
                match self.recover_pipe(pipe) {
                    Ok(()) => Err(error),
                    Err(_) => Err(UsbError::NoDevice),
                }
            }
        }
    }

    fn late_transfer_event(&mut self, slot: u8, dci: u8, pointer: u64) -> Option<Event> {
        self.drain_events();
        let same = |event: &Event| {
            event.kind() == TRB_TRANSFER_EVENT
                && event.slot() == slot
                && event.endpoint() == dci
        };
        let position = self
            .events
            .iter()
            .position(|event| same(event) && event.pointer() == pointer)
            .or_else(|| {
                self.events
                    .iter()
                    .position(|event| same(event) && event.completion() != COMP_SUCCESS)
            })?;
        Some(self.events.remove(position))
    }

    fn log_bulk_failure(
        &mut self,
        index: usize,
        slot: u8,
        pointer: u64,
        timeout: u64,
        error: UsbError,
    ) {
        let (dci, endpoint, max_packet) = {
            let entry = &self.pipes[index];
            (entry.dci, entry.pipe.endpoint, entry.pipe.max_packet)
        };
        let address = self.pipes[index].pipe.target.address as usize;
        let state = self.endpoint_state(address, dci).unwrap_or(EP_STATE_ERROR);
        let dequeue = self.endpoint_dequeue(address, dci).unwrap_or(0);
        let (next, cycle) = self.pipes[index].ring.next_dequeue();
        bootlog::log(&format!(
            "USB: bulk {} s{} ep={:#04x} dci{} state={} deq={:#x} next={:#x} cycle={} mps={} trb={:#x} timeout={}\n",
            error_label(error),
            slot,
            endpoint,
            dci,
            state_label(state),
            dequeue,
            next,
            cycle as u8,
            max_packet,
            pointer,
            timeout
        ));
    }

    fn legacy_handoff(&self, hccparams1: u32) {
        let start = ((hccparams1 >> XHCI_XECP_SHIFT) & XHCI_XECP_MASK) as usize;
        if start == 0 {
            bootlog::log(&format!(
                "USB: xHCI legacy capability not found, HCCPARAMS1 {:#010x} has no extended capabilities\n",
                hccparams1
            ));
            return;
        }
        let mut trail = String::new();
        for capability in ExtendedCapabilities::new(&self.regs, hccparams1) {
            if !trail.is_empty() {
                trail.push_str(", ");
            }
            trail.push_str(&format!(
                "{}@{:#x}={:#010x}",
                capability.id, capability.offset, capability.value
            ));
            if capability.id != XHCI_ECP_ID_LEGACY {
                continue;
            }
            let value = capability.value;
            let offset = capability.offset * 4;
            if value & XHCI_LEGACY_BIOS_OWNED == 0 {
                bootlog::log(&format!(
                    "USB: xHCI legacy capability at {:#x}, BIOS_OWNED 0, OS_OWNED {}, handoff not required\n",
                    offset,
                    u8::from(value & XHCI_LEGACY_OS_OWNED != 0)
                ));
                return;
            }
            bootlog::log(&format!(
                "USB: xHCI legacy capability at {:#x}, BIOS_OWNED 1, OS_OWNED {}, requesting handoff\n",
                offset,
                u8::from(value & XHCI_LEGACY_OS_OWNED != 0)
            ));
            self.regs.write_cap32(offset, value | XHCI_LEGACY_OS_OWNED);
            if self.wait_for(HANDOFF_TIMEOUT_MS, || {
                self.regs.read_cap32(offset) & XHCI_LEGACY_BIOS_OWNED == 0
            }) {
                bootlog::log("USB: xHCI legacy handoff complete\n");
            } else {
                bootlog::log("USB: xHCI legacy handoff timed out, continuing\n");
            }
            return;
        }
        bootlog::log(&format!(
            "USB: xHCI legacy capability not found, HCCPARAMS1 {:#010x}, XECP {} (byte {:#x}), chain [{}]\n",
            hccparams1, start, start * 4, trail
        ));
    }

    fn halted(&self) -> bool {
        self.regs.read_op32(XHCI_OP_USBSTS) & XHCI_STS_HALTED != 0
    }

    fn halt(&self) -> bool {
        self.regs
            .clear_op32(XHCI_OP_USBCMD, XHCI_CMD_RUN | XHCI_CMD_RESET);
        if self.wait_for(HALT_TIMEOUT_MS, || self.halted()) {
            return true;
        }
        self.regs.write_op32(XHCI_OP_USBCMD, 0);
        self.wait_for(HALT_TIMEOUT_MS, || self.halted())
    }

    fn reset(&mut self) -> bool {
        let halted = self.halt();
        bootlog::log(&format!(
            "USB: xHCI halt: USBCMD {:#010x}, USBSTS {:#010x}, halted {}\n",
            self.regs.read_op32(XHCI_OP_USBCMD),
            self.regs.read_op32(XHCI_OP_USBSTS),
            halted as u8
        ));
        if !halted {
            bootlog::log("USB: xHCI reset skipped, controller did not halt\n");
            return false;
        }

        self.regs.write_op32(XHCI_OP_USBCMD, XHCI_CMD_RESET);
        if !self.wait_for(RESET_TIMEOUT_MS, || self.reset_complete()) {
            bootlog::log(&format!(
                "USB: xHCI reset incomplete: USBCMD {:#010x}, USBSTS {:#010x}\n",
                self.regs.read_op32(XHCI_OP_USBCMD),
                self.regs.read_op32(XHCI_OP_USBSTS)
            ));
            return false;
        }
        if !self.wait_for(RESET_TIMEOUT_MS, || self.halted()) {
            bootlog::log(&format!(
                "USB: xHCI reset complete but controller not halted: USBCMD {:#010x}, USBSTS {:#010x}\n",
                self.regs.read_op32(XHCI_OP_USBCMD),
                self.regs.read_op32(XHCI_OP_USBSTS)
            ));
            return false;
        }
        bootlog::log(&format!(
            "USB: xHCI after reset: USBCMD {:#010x}, USBSTS {:#010x}, halted 1\n",
            self.regs.read_op32(XHCI_OP_USBCMD),
            self.regs.read_op32(XHCI_OP_USBSTS)
        ));

        self.regs.write_op32(XHCI_OP_CONFIG, self.max_slots as u32);
        self.regs.write_op64(XHCI_OP_DCBAAP, self.dcbaa.page(0) as u64);
        if let Some(scratchpads) = &self.scratchpads {
            scratchpads.program(&self.dcbaa);
        }

        self.event.prepare();
        self.regs.write_rt32(XHCI_RT_ERSTSZ, 1);
        self.regs.write_rt64(XHCI_RT_ERSTBA, self.event.erst_base() as u64);
        self.regs.write_rt32(XHCI_RT_IMOD, 0);
        self.regs.write_rt32(XHCI_RT_IMAN, 0);
        self.acknowledge_event();

        let config = self.regs.read_op32(XHCI_OP_CONFIG);
        let dcbaap = self.regs.read_op64(XHCI_OP_DCBAAP);
        if config & XHCI_CONFIG_SLOTS_MASK != self.max_slots as u32
            || dcbaap != self.dcbaa.page(0) as u64
        {
            bootlog::log(&format!(
                "USB: xHCI registers rejected after reset: CONFIG {:#06x} want {}, DCBAAP read {:#018x} want {:#018x}\n",
                config,
                self.max_slots,
                dcbaap,
                self.dcbaa.page(0)
            ));
            return false;
        }

        fence(Ordering::SeqCst);
        let crcr = self.command.base() as u64 | XHCI_CRCR_RCS as u64;
        let mut committed = 0;
        let mut rejected = 0;
        for _ in 0..CRCR_ATTEMPTS {
            self.regs.write_op64(XHCI_OP_CRCR, crcr);
            committed = self.regs.read_op64(XHCI_OP_CRCR);
            if committed & CRCR_ADDR_MASK == crcr & CRCR_ADDR_MASK {
                break;
            }
            rejected += 1;
            delay_ms(CRCR_RETRY_MS);
        }
        let crcr_readable = committed & CRCR_ADDR_MASK == crcr & CRCR_ADDR_MASK;
        if rejected > 0 {
            bootlog::log(&format!(
                "USB: xHCI CRCR write rejected {} time(s), read {:#018x}, USBCMD {:#010x}, USBSTS {:#010x}\n",
                rejected,
                committed,
                self.regs.read_op32(XHCI_OP_USBCMD),
                self.regs.read_op32(XHCI_OP_USBSTS)
            ));
        }

        self.regs.set_op32(XHCI_OP_USBCMD, XHCI_CMD_RUN);
        if !self.wait_for(HALT_TIMEOUT_MS, || !self.halted()) {
            bootlog::log("USB: xHCI did not start in time\n");
            return false;
        }

        if !crcr_readable {
            bootlog::log("USB: xHCI CRCR stays zero, testing command ring with no-op\n");
            if self
                .execute_command("no-op", Trb::command(TRB_NOOP_COMMAND, 0, 0, 0))
                .is_err()
            {
                bootlog::log("USB: xHCI command ring unusable, controller disabled\n");
                return false;
            }
            bootlog::log("USB: xHCI command ring accepted despite unreadable CRCR\n");
        }

        bootlog::log(&format!(
            "USB: xHCI running, USBCMD {:#010x}, USBSTS {:#010x}, CONFIG {:#06x}, CRCR {:#018x}, DCBAAP {:#018x}\n",
            self.regs.read_op32(XHCI_OP_USBCMD),
            self.regs.read_op32(XHCI_OP_USBSTS),
            config,
            self.regs.read_op64(XHCI_OP_CRCR),
            dcbaap
        ));
        true
    }

    fn reset_complete(&self) -> bool {
        self.regs.read_op32(XHCI_OP_USBCMD) & XHCI_CMD_RESET == 0
            && self.regs.read_op32(XHCI_OP_USBSTS) & XHCI_STS_NOT_READY == 0
    }

    fn ensure_port_power(&self, port: usize) -> bool {
        let status = self.regs.read_port32(port);
        if status & XHCI_PORT_PP != 0 {
            return true;
        }
        self.regs
            .write_port32(port, neutral_port(status) | XHCI_PORT_PP);
        delay_ms(PORT_POWER_MS);
        let status = self.regs.read_port32(port);
        if status & XHCI_PORT_PP != 0 {
            return true;
        }
        bootlog::log(&format!(
            "USB: xHCI port {}: power did not engage, PORTSC {:#010x} ({})\n",
            port + 1,
            status,
            port_state(status)
        ));
        false
    }

    fn power_ports(&self) {
        let mut changed = 0;
        for port in 0..self.port_count as usize {
            self.regs.write_port_pmsc(port, 0);
            let status = self.regs.read_port32(port);
            if status & XHCI_PORT_PP == 0 {
                self.regs
                    .write_port32(port, neutral_port(status) | XHCI_PORT_PP);
                changed += 1;
            }
        }
        if changed > 0 {
            delay_ms(PORT_POWER_MS);
        }
        bootlog::log("USB: xHCI link power management disabled\n");
        if self.connected_ports() == 0 {
            self.wait_for(PORT_CONNECT_TIMEOUT_MS, || self.connected_ports() > 0);
        }
    }

    fn trace_ports(&self) -> usize {
        let mut powered = 0;
        let mut connected = 0;
        for port in 0..self.port_count as usize {
            let status = self.regs.read_port32(port);
            if status & XHCI_PORT_PP != 0 {
                powered += 1;
            }
            if status & XHCI_PORT_CCS != 0 {
                connected += 1;
            }
            if status & (XHCI_PORT_CCS | XHCI_PORT_PED) != 0 {
                bootlog::log(&format!(
                    "USB: xHCI port {}{}: PORTSC {:#010x} ({})\n",
                    port + 1,
                    self.port_tag(port),
                    status,
                    port_state(status)
                ));
            }
        }
        self.trace_ranges();
        bootlog::log(&format!(
            "USB: xHCI: {} port(s), {} powered, {} connected\n",
            self.port_count, powered, connected
        ));
        connected
    }

    fn trace_ranges(&self) {
        for protocol in &self.protocols {
            let mut powered = 0;
            let mut connected = 0;
            for port in protocol.first..=protocol.last() {
                let status = self.regs.read_port32(port);
                if status & XHCI_PORT_PP != 0 {
                    powered += 1;
                }
                if status & XHCI_PORT_CCS != 0 {
                    connected += 1;
                }
            }
            bootlog::log(&format!(
                "USB: xHCI ports {}-{}: {}, {} port(s), {} powered, {} connected\n",
                protocol.first + 1,
                protocol.last() + 1,
                protocol_label(protocol.revision),
                protocol.count,
                powered,
                connected
            ));
        }
    }

    fn port_tag(&self, port: usize) -> String {
        match self.port_revision(port) {
            Some(revision) => format!(" ({})", protocol_label(revision)),
            None => String::new(),
        }
    }

    fn port_revision(&self, port: usize) -> Option<u8> {
        self.protocols
            .iter()
            .find(|protocol| protocol.contains(port))
            .map(|protocol| protocol.revision)
    }

    fn connected_ports(&self) -> usize {
        (0..self.port_count as usize)
            .filter(|port| self.regs.read_port32(*port) & XHCI_PORT_CCS != 0)
            .count()
    }

    fn clear_port_changes(&self, port: usize) {
        let status = self.regs.read_port32(port);
        self.regs
            .write_port32(port, neutral_port(status) | XHCI_PORT_CHANGES);
    }

    fn set_link_state(&self, port: usize, state: u32) {
        let status = self.regs.read_port32(port);
        self.regs.write_port32(
            port,
            (neutral_port(status) & !(XHCI_PORT_PLS_MASK << XHCI_PORT_PLS_SHIFT))
                | (state << XHCI_PORT_PLS_SHIFT)
                | XHCI_PORT_LWS,
        );
    }

    fn resume_port(&self, port: usize) -> bool {
        let status = self.regs.read_port32(port);
        if port_pls(status) != XHCI_PORT_PLS_U3 {
            return true;
        }
        if self.port_revision(port) != Some(XHCI_PROTOCOL_REVISION_USB3) {
            self.set_link_state(port, XHCI_PORT_PLS_RESUME);
            delay_ms(PORT_RESUME_MS);
        }
        self.set_link_state(port, XHCI_PORT_PLS_U0);
        let resumed = self.wait_for(PORT_RESUME_TIMEOUT_MS, || {
            port_pls(self.regs.read_port32(port)) == XHCI_PORT_PLS_U0
        });
        let status = self.regs.read_port32(port);
        if !resumed {
            bootlog::log(&format!(
                "USB: xHCI port {}: resume failed, PORTSC {:#010x} ({})\n",
                port + 1,
                status,
                port_state(status)
            ));
        }
        resumed
    }

    fn power_cycle_port(&self, port: usize) -> bool {
        let status = self.regs.read_port32(port);
        if status & XHCI_PORT_PP == 0 {
            return false;
        }
        self.regs
            .write_port32(port, neutral_port(status) & !XHCI_PORT_PP);
        delay_ms(PORT_POWER_OFF_MS);
        let off = self.regs.read_port32(port);
        if off & XHCI_PORT_PP != 0 {
            bootlog::log(&format!(
                "USB: xHCI port {}: port power is not switchable, PORTSC {:#010x}\n",
                port + 1,
                off
            ));
            return false;
        }
        self.regs
            .write_port32(port, neutral_port(off) | XHCI_PORT_PP);
        delay_ms(PORT_POWER_MS);
        let reconnected = self.wait_for(PORT_RECONNECT_TIMEOUT_MS, || {
            self.regs.read_port32(port) & XHCI_PORT_CCS != 0
        });
        bootlog::log(&format!(
            "USB: xHCI port {}: power cycled, PORTSC {:#010x} -> {:#010x} ({})\n",
            port + 1,
            off,
            self.regs.read_port32(port),
            if reconnected {
                "reconnected"
            } else {
                "no device detected"
            }
        ));
        reconnected
    }

    fn reset_port(&self, port: usize, progress: &mut dyn FnMut()) -> bool {
        let mut status = self.regs.read_port32(port);
        if status & XHCI_PORT_CCS == 0 {
            bootlog::log(&format!(
                "USB: xHCI port {}: disconnected before reset, PORTSC {:#010x} ({})\n",
                port + 1,
                status,
                port_state(status)
            ));
            return false;
        }
        if status & XHCI_PORT_OCA != 0 {
            bootlog::log(&format!(
                "USB: xHCI port {}: over-current detected, PORTSC {:#010x} ({})\n",
                port + 1,
                status,
                port_state(status)
            ));
            return false;
        }
        if status & XHCI_PORT_PR != 0 {
            bootlog::log(&format!(
                "USB: xHCI port {}: previous reset never completed, PORTSC {:#010x} ({})\n",
                port + 1,
                status,
                port_state(status)
            ));
            return false;
        }
        if port_pls(status) == XHCI_PORT_PLS_HOT_RESET {
            bootlog::log(&format!(
                "USB: xHCI port {}: link stuck in hot reset, power cycling, PORTSC {:#010x} ({})\n",
                port + 1,
                status,
                port_state(status)
            ));
            if !self.power_cycle_port(port) {
                return false;
            }
            progress();
            self.clear_port_changes(port);
            status = self.regs.read_port32(port);
            if status & XHCI_PORT_CCS == 0 {
                bootlog::log(&format!(
                    "USB: xHCI port {}: disconnected after power cycle, PORTSC {:#010x} ({})\n",
                    port + 1,
                    status,
                    port_state(status)
                ));
                return false;
            }
        }
        self.issue_reset(port, status, progress)
    }

    fn issue_reset(&self, port: usize, status: u32, progress: &mut dyn FnMut()) -> bool {
        let write = neutral_port(status) | XHCI_PORT_PR;
        bootlog::log(&format!(
            "USB: xHCI port {}: reset write {:#010x} over PORTSC {:#010x} ({})\n",
            port + 1,
            write,
            status,
            port_state(status)
        ));
        self.regs.write_port32(port, write);
        progress();
        let started = timer::uptime_ms();
        let sampled = core::cell::Cell::new(started);
        let seen = core::cell::Cell::new(status);
        let complete = self.wait_for(PORT_RESET_TIMEOUT_MS, move || {
            let now = timer::uptime_ms();
            if now.saturating_sub(sampled.get()) < PORT_TRACE_STEP_MS {
                return false;
            }
            sampled.set(now);
            let current = self.regs.read_port32(port);
            let previous = seen.replace(current);
            if current != previous {
                bootlog::log(&format!(
                    "USB: xHCI port {}: reset trace +{} ms, PORTSC {:#010x} -> {:#010x} ({})\n",
                    port + 1,
                    now.saturating_sub(started),
                    previous,
                    current,
                    port_state(current)
                ));
            }
            seen.get() != status && current & XHCI_PORT_PR == 0 && current & XHCI_PORT_PED != 0
        });
        let elapsed = timer::uptime_ms().saturating_sub(started);
        let status = self.regs.read_port32(port);
        bootlog::log(&format!(
            "USB: xHCI port {}: reset {} after {} ms, PORTSC {:#010x} ({})\n",
            port + 1,
            if complete { "complete" } else { "timeout" },
            elapsed,
            status,
            port_state(status)
        ));
        self.clear_port_changes(port);
        progress();
        complete
    }

    fn port_speed(&self, port: usize, status: u32) -> Option<DeviceSpeed> {
        let code = port_speed_code(status);
        if self.port_revision(port) == Some(XHCI_PROTOCOL_REVISION_USB3) && code != 0 && code != 4 {
            bootlog::log(&format!(
                "USB: xHCI port {}: USB 3.x port reports speed code {}, mapping by code\n",
                port + 1,
                code
            ));
        }
        match code {
            1 => Some(DeviceSpeed::Full),
            2 => Some(DeviceSpeed::Low),
            3 => Some(DeviceSpeed::High),
            4 => Some(DeviceSpeed::Super),
            other => {
                bootlog::log(&format!(
                    "USB: xHCI port {}: unknown device speed {}\n",
                    port + 1,
                    other
                ));
                None
            }
        }
    }

    fn prepare_port(
        &self,
        port: usize,
        retry: bool,
        progress: &mut dyn FnMut(),
    ) -> Option<DeviceSpeed> {
        if !self.ensure_port_power(port) {
            return None;
        }
        self.clear_port_changes(port);
        if retry {
            self.power_cycle_port(port);
        }
        if !self.resume_port(port) {
            return None;
        }
        self.clear_port_changes(port);
        if !self.reset_port(port, progress) {
            return None;
        }
        delay_ms(PORT_SETTLE_MS);
        self.clear_port_changes(port);
        let status = self.regs.read_port32(port);
        if status & XHCI_PORT_CCS == 0 {
            bootlog::log(&format!(
                "USB: xHCI port {}: disconnected during reset, PORTSC {:#010x} ({})\n",
                port + 1,
                status,
                port_state(status)
            ));
            return None;
        }
        if status & XHCI_PORT_PED == 0 {
            bootlog::log(&format!(
                "USB: xHCI port {}: not enabled after reset, PORTSC {:#010x} ({})\n",
                port + 1,
                status,
                port_state(status)
            ));
            return None;
        }
        self.port_speed(port, status)
    }

    fn scan_ports(&mut self, trace: bool, progress: &mut dyn FnMut()) {
        self.power_ports();
        let connected = if trace {
            self.trace_ports()
        } else {
            self.connected_ports()
        };
        if connected == 0 {
            return;
        }
        let deadline = timer::deadline_ms(PORT_SCAN_TOTAL_MS);
        for port in 0..self.port_count as usize {
            if self.budget.expired() || timer::timeout_elapsed(deadline) {
                bootlog::log(&format!(
                    "USB: xHCI {:02x}:{:02x}.{}: port scan stopped ({}), {} port(s) not scanned\n",
                    self.location.0,
                    self.location.1,
                    self.location.2,
                    if self.budget.expired() {
                        "host budget"
                    } else {
                        "total limit"
                    },
                    self.port_count as usize - port
                ));
                break;
            }
            let status = self.regs.read_port32(port);
            if status & XHCI_PORT_CCS == 0 {
                self.claimed[port] = false;
                self.failures[port] = 0;
                continue;
            }
            if self.claimed[port] {
                continue;
            }
            self.claim_port(port, progress);
        }
    }

    fn record_failure(&mut self, port: usize) {
        let failures = self.failures[port].saturating_add(1);
        self.failures[port] = failures;
        if failures >= PORT_ATTEMPTS {
            bootlog::log(&format!(
                "USB: xHCI port {}: giving up after {} attempt(s)\n",
                port + 1,
                failures
            ));
        }
    }

    fn claim_port(&mut self, port: usize, progress: &mut dyn FnMut()) {
        let failures = self.failures[port];
        if failures >= PORT_ATTEMPTS {
            return;
        }
        progress();
        let Some(speed) = self.prepare_port(port, failures > 0, progress) else {
            bootlog::log(&format!(
                "USB: xHCI port {}: attempt {} of {} failed\n",
                port + 1,
                failures + 1,
                PORT_ATTEMPTS
            ));
            self.record_failure(port);
            progress();
            return;
        };
        bootlog::log(&format!(
            "USB: xHCI port {}: {}-speed device connected\n",
            port + 1,
            speed.name()
        ));
        match enumerate(self, speed, None, port as u8 + 1) {
            Ok(_) => {
                self.claimed[port] = true;
                self.failures[port] = 0;
                progress();
            }
            Err(error) => {
                let status = self.regs.read_port32(port);
                bootlog::log(&format!(
                    "USB: xHCI port {}: attempt {} of {} failed: {:?}, PORTSC {:#010x} ({})\n",
                    port + 1,
                    failures + 1,
                    PORT_ATTEMPTS,
                    error,
                    status,
                    port_state(status)
                ));
                self.record_failure(port);
                progress();
            }
        }
    }
}

fn port_pls(status: u32) -> u32 {
    (status >> XHCI_PORT_PLS_SHIFT) & XHCI_PORT_PLS_MASK
}

fn port_speed_code(status: u32) -> u32 {
    (status >> XHCI_PORT_SPEED_SHIFT) & XHCI_PORT_SPEED_MASK
}

fn neutral_port(status: u32) -> u32 {
    status & (XHCI_PORT_RO_MASK | XHCI_PORT_RWS_MASK)
}

fn protocol_label(revision: u8) -> &'static str {
    match revision {
        XHCI_PROTOCOL_REVISION_USB2 => "USB 2.0",
        XHCI_PROTOCOL_REVISION_USB3 => "USB 3.x",
        _ => "USB unknown",
    }
}

fn pls_label(status: u32) -> &'static str {
    match port_pls(status) {
        0 => "u0",
        1 => "u1",
        2 => "u2",
        3 => "u3",
        4 => "disabled",
        5 => "rx-detect",
        6 => "inactive",
        7 => "polling",
        8 => "recovery",
        9 => "hot-reset",
        10 => "compliance",
        11 => "test",
        15 => "resume",
        _ => "pls-unknown",
    }
}

fn port_state(status: u32) -> alloc::string::String {
    let mut flags: Vec<&str> = Vec::new();
    if status & XHCI_PORT_CCS != 0 {
        flags.push("connected");
    }
    if status & XHCI_PORT_PED != 0 {
        flags.push("enabled");
    }
    if status & XHCI_PORT_PP != 0 {
        flags.push("powered");
    }
    if status & XHCI_PORT_PR != 0 {
        flags.push("resetting");
    }
    if status & XHCI_PORT_CSC != 0 {
        flags.push("connect-change");
    }
    if status & XHCI_PORT_PRC != 0 {
        flags.push("reset-change");
    }
    if status & XHCI_PORT_PLC != 0 {
        flags.push("link-change");
    }
    if status & XHCI_PORT_OCC != 0 {
        flags.push("over-current");
    }
    flags.push(pls_label(status));
    flags.push(match (status >> XHCI_PORT_SPEED_SHIFT) & XHCI_PORT_SPEED_MASK {
        1 => "full-speed",
        2 => "low-speed",
        3 => "high-speed",
        4 => "super-speed",
        _ => "no-speed",
    });
    flags.join(", ")
}

fn transfer_result(event: Event, requested: usize) -> Result<usize, UsbError> {
    if let Some(error) = completion_error(event.completion()) {
        return Err(error);
    }
    let residual = event.residual().min(requested);
    Ok(requested - residual)
}

struct Scratchpads {
    count: usize,
    array: DmaMemory,
    pages: DmaMemory,
}

impl Scratchpads {
    fn new(count: usize) -> Option<Self> {
        Some(Self {
            count,
            array: DmaMemory::new(count.div_ceil(512))?,
            pages: DmaMemory::new(count)?,
        })
    }

    fn program(&self, dcbaa: &DmaMemory) {
        for index in 0..self.count {
            write_qword(self.array.page(0) + index * 8, self.pages.page(index) as u64);
        }
        write_qword(dcbaa.page(0), self.array.page(0) as u64);
    }
}

pub fn init(controller: &UsbController, budget: Budget, progress: &mut dyn FnMut()) -> Option<XhciHost> {
    let regs = XhciRegs::new(controller.base as usize);
    let params1 = regs.read_cap32(XHCI_CAP_HCSPARAMS1);
    let params2 = regs.read_cap32(XHCI_CAP_HCSPARAMS2);
    let hccparams1 = regs.read_cap32(XHCI_CAP_HCCPARAMS1);
    let max_slots = (params1 & XHCI_MAX_SLOTS_MASK) as u8;
    let port_count = ((params1 >> XHCI_MAX_PORTS_SHIFT) & XHCI_MAX_PORTS_MASK) as u8;
    let scratchpad_count =
        ((params2 >> XHCI_SCRATCHPAD_SHIFT) & XHCI_SCRATCHPAD_MASK) as usize;
    let context_size = if hccparams1 & XHCI_CSZ != 0 { 64 } else { 32 };
    bootlog::log(&format!(
        "USB: xHCI {}:{:02X}.{} MMIO {:#x}, {} port(s), {} slot(s), HCSPARAMS1 {:#010x}\n",
        controller.bus,
        controller.device,
        controller.function,
        controller.base,
        port_count,
        max_slots,
        params1
    ));
    if max_slots == 0 || port_count == 0 {
        bootlog::log("USB: xHCI reports no usable ports or slots\n");
        return None;
    }

    let dcbaa = DmaMemory::new(1)?;
    let command = TrbRing::new()?;
    let event = EventRing::new()?;
    let data = DmaMemory::new(2)?;
    let bulk = DmaMemory::new(BULK_BUFFER_PAGES)?;
    let scratchpads = if scratchpad_count == 0 {
        None
    } else {
        Some(Scratchpads::new(scratchpad_count)?)
    };
    let mut slots: Vec<Option<Slot>> = Vec::with_capacity(max_slots as usize + 1);
    slots.resize_with(max_slots as usize + 1, || None);
    let protocols = read_protocols(&regs, hccparams1, port_count);
    bootlog::log(&format!(
        "USB: xHCI port power control: {}\n",
        if params1 & HC_S_PARAMS_PPC != 0 {
            "per-port"
        } else {
            "always on"
        }
    ));

    let mut host = XhciHost {
        regs,
        max_slots,
        port_count,
        context_size,
        dcbaa,
        command,
        event,
        data,
        bulk,
        scratchpads,
        slots,
        quarantine: Vec::new(),
        pipes: Vec::new(),
        devices: Vec::new(),
        events: Vec::new(),
        claimed: alloc::vec![false; port_count as usize],
        attach_reported: alloc::vec![false; port_count as usize],
        failures: alloc::vec![0u8; port_count as usize],
        protocols,
        location: (controller.bus, controller.device, controller.function),
        budget,
    };
    host.legacy_handoff(hccparams1);
    if !host.reset() {
        bootlog::log(&format!(
            "USB: xHCI {}:{:02X}.{} disabled, reset did not complete\n",
            controller.bus, controller.device, controller.function
        ));
        return None;
    }
    host.scan_ports(true, progress);
    Some(host)
}
