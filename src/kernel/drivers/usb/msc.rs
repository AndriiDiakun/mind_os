use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use crate::kernel::drivers::block::{BlockDevice, SECTOR_SIZE};
use crate::kernel::drivers::usb::descriptor::{
    parse_interfaces, read_config, EndpointDescriptor, InterfaceDescriptor,
};
use crate::kernel::drivers::usb::device::{DeviceKey, UsbDevice, UsbTarget};
use crate::kernel::drivers::usb::error::UsbError;
use crate::kernel::drivers::usb::events::{self, EventData, EventKind};
use crate::kernel::drivers::usb::host::{PortLocation, UsbHost};
use crate::kernel::drivers::usb::trace::AttachTrace;
use crate::kernel::drivers::usb::protocol::{
    SetupPacket, ENDPOINT_DIR_IN, ENDPOINT_TRANSFER_BULK,
};
use crate::kernel::drivers::usb::Budget;
use crate::kernel::fs::FsError;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::sync::SpinMutex;

const MSC_CLASS: u8 = 0x08;
const MSC_PROTOCOL_BOT: u8 = 0x50;
const BULK_ONLY_RESET: u8 = 0xFF;

const CBW_SIZE: usize = 31;
const CSW_SIZE: usize = 13;
const CBW_SIGNATURE: u32 = 0x4342_5355;
const CSW_SIGNATURE: u32 = 0x5342_5355;
const CBW_FLAG_IN: u8 = 0x80;
const CSW_STATUS_PASSED: u8 = 0;
const CSW_STATUS_FAILED: u8 = 1;
const CSW_STATUS_PHASE: u8 = 2;

const SCSI_TEST_UNIT_READY: u8 = 0x00;
const SCSI_REQUEST_SENSE: u8 = 0x03;
const SCSI_INQUIRY: u8 = 0x12;
const SCSI_READ_CAPACITY: u8 = 0x25;
const SCSI_READ10: u8 = 0x28;
const SCSI_WRITE10: u8 = 0x2A;
const SCSI_SYNCHRONIZE10: u8 = 0x35;

const INQUIRY_BYTES: usize = 36;
const SENSE_BYTES: usize = 18;
const SENSE_NOT_READY: u8 = 0x02;
const SENSE_ILLEGAL_REQUEST: u8 = 0x05;
const SENSE_UNIT_ATTENTION: u8 = 0x06;
const CAPACITY_BYTES: usize = 8;
const CAPACITY_ATTEMPTS: usize = 2;
const CAPACITY_RETRY_MS: u64 = 100;
const COMMAND_ATTEMPTS: u32 = 16;
const HARD_ATTEMPTS: u32 = 3;
const RECOVERY_ATTEMPTS: u32 = 2;
const PROBE_HARD_ATTEMPTS: u32 = 1;
const PROBE_RECOVERY_ATTEMPTS: u32 = 1;
const RUNTIME_BUDGET_MS: u64 = 2_000;
const SYNC_BUDGET_MS: u64 = 8_000;

const NO_DRIVE_ID: u8 = u8::MAX;

static NEXT_TAG: AtomicU32 = AtomicU32::new(1);
static NEXT_DRIVE_ID: AtomicU8 = AtomicU8::new(NO_DRIVE_ID);
static STORAGE: SpinMutex<Vec<Storage>> = SpinMutex::new(Vec::new());

#[derive(Clone)]
struct Storage {
    key: DeviceKey,
    id: Option<u8>,
    host: usize,
    location: PortLocation,
    target: UsbTarget,
    interface: u8,
    in_pipe: u8,
    out_pipe: u8,
    in_endpoint: u8,
    out_endpoint: u8,
    model: String,
    sectors: u32,
    dead: Arc<AtomicBool>,
    no_flush: Arc<AtomicBool>,
}

impl Storage {
    fn alive(&self) -> bool {
        !self.dead.load(Ordering::Relaxed)
    }

    fn mark_dead(&self) {
        if !self.dead.swap(true, Ordering::Relaxed) {
            bootlog::log(&format!(
                "USB: msc addr {}: reset recovery failed, drive disabled for this session\n",
                self.target.address
            ));
        }
    }

    fn mark_detached(&self) {
        if !self.dead.swap(true, Ordering::Relaxed) {
            bootlog::log(&format!(
                "USB: msc addr {}: device detached, drive disabled for this session\n",
                self.target.address
            ));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Cbw,
    Data,
    Csw,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AttachOutcome {
    Attached,
    Ignored,
    Failed(UsbError),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Recovery {
    Full,
    Probe,
}

impl Recovery {
    fn hard_attempts(self) -> u32 {
        match self {
            Self::Full => HARD_ATTEMPTS,
            Self::Probe => PROBE_HARD_ATTEMPTS,
        }
    }

    fn recovery_attempts(self) -> u32 {
        match self {
            Self::Full => RECOVERY_ATTEMPTS,
            Self::Probe => PROBE_RECOVERY_ATTEMPTS,
        }
    }

    fn capacity_attempts(self) -> usize {
        match self {
            Self::Full => CAPACITY_ATTEMPTS,
            Self::Probe => 1,
        }
    }
}

#[derive(Clone, Copy)]
enum BotFailure {
    Transport(Stage, UsbError),
    Status(u8),
}

impl BotFailure {
    fn stage(self) -> Stage {
        match self {
            Self::Transport(stage, _) => stage,
            Self::Status(_) => Stage::Csw,
        }
    }

    fn error(self) -> UsbError {
        match self {
            Self::Transport(_, error) => error,
            Self::Status(_) => UsbError::Halted,
        }
    }
}

enum Phase<'a> {
    None,
    In(&'a mut [u8]),
    Out(&'a [u8]),
}

pub struct UsbDrive {
    id: u8,
    storage: Storage,
}

impl BlockDevice for UsbDrive {
    fn id(&self) -> u8 {
        self.id
    }

    fn model(&self) -> &str {
        &self.storage.model
    }

    fn sectors(&self) -> u32 {
        self.storage.sectors
    }

    fn is_removable(&self) -> bool {
        true
    }

    fn is_online(&self) -> bool {
        self.storage.alive()
    }

    fn read_sector(&self, lba: u32, buf: &mut [u8]) -> Result<(), FsError> {
        if buf.len() < SECTOR_SIZE {
            return Err(FsError::BufferTooSmall);
        }
        if lba >= self.storage.sectors {
            return Err(FsError::ReadError);
        }
        let mut hosts = super::HOSTS.lock();
        let host = hosts
            .get_mut(self.storage.host)
            .ok_or(FsError::NoDrive)?;
        let mut cdb = block_cdb(SCSI_READ10, lba, 1);
        let mut phase = Phase::In(&mut buf[..SECTOR_SIZE]);
        runtime_command(host.as_mut(), &self.storage, &mut cdb, &mut phase)
            .map_err(|_| FsError::ReadError)
    }

    fn write_sector(&self, lba: u32, buf: &[u8]) -> Result<(), FsError> {
        if buf.len() < SECTOR_SIZE {
            return Err(FsError::BufferTooSmall);
        }
        if lba >= self.storage.sectors {
            return Err(FsError::WriteError);
        }
        let mut hosts = super::HOSTS.lock();
        let host = hosts
            .get_mut(self.storage.host)
            .ok_or(FsError::NoDrive)?;
        let mut cdb = block_cdb(SCSI_WRITE10, lba, 1);
        let mut phase = Phase::Out(&buf[..SECTOR_SIZE]);
        runtime_command(host.as_mut(), &self.storage, &mut cdb, &mut phase)
            .map_err(|_| FsError::WriteError)
    }

    fn write_sectors(&self, lba: u32, count: u32, buf: &[u8]) -> Result<(), FsError> {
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
            lba,
            count,
            self.storage.sectors,
        ) {
            return Err(FsError::WriteError);
        }
        let mut hosts = super::HOSTS.lock();
        let host = hosts
            .get_mut(self.storage.host)
            .ok_or(FsError::NoDrive)?;
        let mut data = Buffer::Out(buf);
        transfer_sectors(
            host.as_mut(),
            &self.storage,
            SCSI_WRITE10,
            lba,
            count,
            &mut data,
        )
        .map_err(|_| FsError::WriteError)
    }

    fn read_sectors(&self, lba: u32, count: u32, buf: &mut [u8]) -> Result<(), FsError> {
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
            lba,
            count,
            self.storage.sectors,
        ) {
            return Err(FsError::ReadError);
        }
        let mut hosts = super::HOSTS.lock();
        let host = hosts
            .get_mut(self.storage.host)
            .ok_or(FsError::NoDrive)?;
        let mut data = Buffer::In(buf);
        transfer_sectors(
            host.as_mut(),
            &self.storage,
            SCSI_READ10,
            lba,
            count,
            &mut data,
        )
        .map_err(|_| FsError::ReadError)
    }

    fn sync(&self) {
        if !self.storage.alive() || self.storage.no_flush.load(Ordering::Relaxed) {
            return;
        }
        let mut hosts = super::HOSTS.lock();
        let Some(host) = hosts.get_mut(self.storage.host) else {
            return;
        };
        let budget = Budget::after(SYNC_BUDGET_MS);
        host.set_budget(budget);
        let mut cdb = [0u8; 10];
        cdb[0] = SCSI_SYNCHRONIZE10;
        let mut phase = Phase::None;
        let result = bot(
            host.as_mut(),
            &self.storage,
            &mut cdb,
            10,
            &mut phase,
            budget,
            Recovery::Full,
        );
        host.set_budget(budget.relaxed());
        if result.is_err() {
            if self.storage.no_flush.load(Ordering::Relaxed) {
                bootlog::log(&format!(
                    "USB: {} does not support cache flush, skipping it for this session\n",
                    self.storage.model
                ));
            } else {
                bootlog::log(&format!(
                    "USB: {} cache flush failed\n",
                    self.storage.model
                ));
            }
        }
    }
}

enum Buffer<'a> {
    In(&'a mut [u8]),
    Out(&'a [u8]),
}

fn transfer_sectors(
    host: &mut dyn UsbHost,
    storage: &Storage,
    opcode: u8,
    lba: u32,
    count: u32,
    buffer: &mut Buffer<'_>,
) -> Result<(), UsbError> {
    let chunk = (host.bulk_limit() / SECTOR_SIZE).max(1) as u32;
    let mut done = 0u32;
    while done < count {
        let run = (count - done).min(chunk);
        let start = done as usize * SECTOR_SIZE;
        let end = start + run as usize * SECTOR_SIZE;
        let current_lba = lba.checked_add(done).ok_or(UsbError::Unsupported)?;
        let mut cdb = block_cdb(opcode, current_lba, run as u16);
        let mut phase = match buffer {
            Buffer::In(data) => Phase::In(&mut data[start..end]),
            Buffer::Out(data) => Phase::Out(&data[start..end]),
        };
        runtime_command(host, storage, &mut cdb, &mut phase)?;
        done += run;
    }
    Ok(())
}

fn runtime_command(
    host: &mut dyn UsbHost,
    storage: &Storage,
    cdb: &mut [u8],
    phase: &mut Phase<'_>,
) -> Result<(), UsbError> {
    let budget = Budget::after(RUNTIME_BUDGET_MS);
    host.set_budget(budget);
    let result = bot(host, storage, cdb, 10, phase, budget, Recovery::Full);
    host.set_budget(budget.relaxed());
    result
}

pub fn probe(hosts: &mut [Box<dyn UsbHost>], budget: Budget, progress: &mut dyn FnMut()) {
    for host_index in 0..hosts.len() {
        let devices: Vec<UsbDevice> = hosts[host_index].devices().to_vec();
        let total = devices.len();
        for (position, device) in devices.into_iter().enumerate() {
            if budget.expired() {
                bootlog::log(&format!(
                    "USB: storage probe stopped, {} device(s) not probed\n",
                    total - position
                ));
                return;
            }
            attach(hosts, host_index, device, budget);
            progress();
        }
    }
}

pub fn detach(hosts: &mut [Box<dyn UsbHost>], keys: &[DeviceKey]) {
    if keys.is_empty() {
        return;
    }
    for storage in STORAGE.lock().iter() {
        if keys.contains(&storage.key) {
            storage.mark_detached();
            if let Some(host) = hosts.get_mut(storage.host) {
                host.close_pipe(storage.in_pipe);
                host.close_pipe(storage.out_pipe);
            }
        }
    }
}

pub fn sync(hosts: &mut [Box<dyn UsbHost>]) -> bool {
    let mut missing: Vec<DeviceKey> = Vec::new();
    {
        let storages = STORAGE.lock();
        for storage in storages.iter() {
            if storage.alive() && !present(hosts, storage.host, storage.key) {
                missing.push(storage.key);
            }
        }
    }
    let removed = !missing.is_empty();
    detach(hosts, &missing);
    removed
}

fn present(hosts: &[Box<dyn UsbHost>], host_index: usize, key: DeviceKey) -> bool {
    hosts.get(host_index).map_or(false, |host| {
        let location = host.location();
        host.devices()
            .iter()
            .any(|device| DeviceKey::new(location, device) == key)
    })
}

pub fn detect(start_id: u8) -> Vec<Box<dyn BlockDevice>> {
    let mut storages = STORAGE.lock();
    let mut next = start_id;
    for storage in storages.iter() {
        if let Some(id) = storage.id {
            next = next.max(id.saturating_add(1));
        }
    }
    for storage in storages.iter_mut() {
        if storage.id.is_none() && next < NO_DRIVE_ID {
            storage.id = Some(next);
            next += 1;
        }
    }
    NEXT_DRIVE_ID.store(next, Ordering::Relaxed);
    storages
        .iter()
        .filter_map(|storage| {
            storage.id.map(|id| {
                Box::new(UsbDrive {
                    id,
                    storage: storage.clone(),
                }) as Box<dyn BlockDevice>
            })
        })
        .collect()
}

fn take_drive_id() -> Option<u8> {
    let next = NEXT_DRIVE_ID.load(Ordering::Relaxed);
    if next >= NO_DRIVE_ID {
        return None;
    }
    NEXT_DRIVE_ID.store(next + 1, Ordering::Relaxed);
    Some(next)
}

fn attach(hosts: &mut [Box<dyn UsbHost>], host_index: usize, device: UsbDevice, budget: Budget) {
    let _ = attach_with(hosts, host_index, device, budget, Recovery::Full);
}

pub fn attach_location(
    hosts: &mut [Box<dyn UsbHost>],
    host_index: usize,
    location: PortLocation,
    budget: Budget,
) -> AttachOutcome {
    let device = hosts.get(host_index).and_then(|host| {
        host.devices().iter().copied().find(|device| {
            device.root_port == location.root_port
                && location.path.is_prefix_of(device.path())
        })
    });
    match device {
        Some(device) => attach_with(hosts, host_index, device, budget, Recovery::Probe),
        None => AttachOutcome::Ignored,
    }
}

fn attach_with(
    hosts: &mut [Box<dyn UsbHost>],
    host_index: usize,
    device: UsbDevice,
    budget: Budget,
    recovery: Recovery,
) -> AttachOutcome {
    let key = DeviceKey::new(hosts[host_index].location(), &device);
    let previous = {
        let storages = STORAGE.lock();
        storages
            .iter()
            .position(|storage| storage.key == key)
            .map(|index| (index, storages[index].id, storages[index].dead.load(Ordering::Relaxed)))
    };
    if let Some((_, _, false)) = previous {
        return AttachOutcome::Attached;
    }
    let revived_id = previous.and_then(|(_, id, _)| id);
    let target = UsbTarget::of(&device);
    let interface = match find_storage(hosts[host_index].as_mut(), target, device.device_class) {
        Ok(Some(interface)) => interface,
        Ok(None) => return AttachOutcome::Ignored,
        Err(error) => return AttachOutcome::Failed(error),
    };
    let location = PortLocation {
        root_port: device.root_port,
        path: device.path(),
    };
    let mut trace = AttachTrace::new(
        "msc",
        EventKind::Storage,
        host_index as u8,
        location,
        device.address,
    );
    let Some(in_endpoint) = interface
        .endpoints
        .iter()
        .copied()
        .find(|endpoint| bulk_endpoint(*endpoint, true))
    else {
        trace.fail("endpoints", UsbError::Unsupported);
        log_skip(device.address, "no bulk IN endpoint");
        return AttachOutcome::Failed(UsbError::Unsupported);
    };
    let Some(out_endpoint) = interface
        .endpoints
        .iter()
        .copied()
        .find(|endpoint| bulk_endpoint(*endpoint, false))
    else {
        trace.fail("endpoints", UsbError::Unsupported);
        log_skip(device.address, "no bulk OUT endpoint");
        return AttachOutcome::Failed(UsbError::Unsupported);
    };

    let Some(in_pipe) = hosts[host_index].open_bulk(
        target,
        in_endpoint.address,
        in_endpoint.max_packet,
    ) else {
        trace.fail("pipes", UsbError::NoMemory);
        log_skip(device.address, "no free bulk pipe");
        return AttachOutcome::Failed(UsbError::NoMemory);
    };
    let Some(out_pipe) = hosts[host_index].open_bulk(
        target,
        out_endpoint.address,
        out_endpoint.max_packet,
    ) else {
        hosts[host_index].close_pipe(in_pipe);
        trace.fail("pipes", UsbError::NoMemory);
        log_skip(device.address, "no free bulk pipe");
        return AttachOutcome::Failed(UsbError::NoMemory);
    };
    trace.stage("pipes");

    let host = hosts[host_index].as_mut();
    let mut storage = Storage {
        key,
        id: None,
        host: host_index,
        location,
        target,
        interface: interface.number,
        in_pipe,
        out_pipe,
        in_endpoint: in_endpoint.address,
        out_endpoint: out_endpoint.address,
        model: String::from("USB storage"),
        sectors: 0,
        dead: Arc::new(AtomicBool::new(false)),
        no_flush: Arc::new(AtomicBool::new(false)),
    };
    match inquiry(host, &storage, budget, recovery) {
        Ok(model) => storage.model = model,
        Err(error) => {
            hosts[host_index].close_pipe(in_pipe);
            hosts[host_index].close_pipe(out_pipe);
            trace.fail("inquiry", error);
            return AttachOutcome::Failed(error);
        }
    }
    trace.stage("inquiry");
    match capacity(host, &storage, budget, recovery) {
        Ok(sectors) => storage.sectors = sectors,
        Err(error) => {
            hosts[host_index].close_pipe(in_pipe);
            hosts[host_index].close_pipe(out_pipe);
            trace.fail("capacity", error);
            log_skip(device.address, "capacity unavailable");
            return AttachOutcome::Failed(error);
        }
    }
    trace.stage("capacity");

    bootlog::log(&format!(
        "USB: mass storage at addr {}: {}, {} sector(s), endpoints {:#04x}/{:#04x}\n",
        device.address,
        storage.model,
        storage.sectors,
        in_endpoint.address,
        out_endpoint.address
    ));
    storage.id = revived_id.or_else(take_drive_id);
    let mut storages = STORAGE.lock();
    match previous {
        Some((index, _, _)) => storages[index] = storage,
        None => storages.push(storage),
    }
    drop(storages);
    trace.done();
    AttachOutcome::Attached
}

pub fn diagnostics(emit: &mut dyn FnMut(&str)) {
    let storages = STORAGE.lock();
    emit(&format!("storage: {} device(s)", storages.len()));
    for storage in storages.iter() {
        let label = storage.id.map_or('-', |id| (b'A' + id % 26) as char);
        emit(&format!(
            "  drive {} addr {} host {} {} {} sector(s) pipes {}/{} dead {}",
            label,
            storage.target.address,
            storage.host,
            storage.model,
            storage.sectors,
            storage.in_pipe,
            storage.out_pipe,
            storage.dead.load(Ordering::Relaxed) as u8
        ));
    }
}

fn log_skip(address: u8, reason: &str) {
    bootlog::log(&format!(
        "USB: mass storage at addr {}: skipped: {}\n",
        address, reason
    ));
}

fn bulk_endpoint(endpoint: EndpointDescriptor, dir_in: bool) -> bool {
    let is_in = endpoint.address & ENDPOINT_DIR_IN != 0;
    is_in == dir_in
        && endpoint.transfer_type == ENDPOINT_TRANSFER_BULK
        && endpoint.max_packet > 0
}

fn find_storage(
    host: &mut dyn UsbHost,
    target: UsbTarget,
    device_class: u8,
) -> Result<Option<InterfaceDescriptor>, UsbError> {
    let raw = match read_config(host, target) {
        Ok(raw) => raw,
        Err(error) => {
            if device_class == MSC_CLASS {
                log_skip(target.address, "configuration descriptor unreadable");
            }
            return Err(error);
        }
    };
    let interfaces = parse_interfaces(&raw);
    let found = interfaces
        .iter()
        .find(|interface| interface.class == MSC_CLASS && interface.protocol == MSC_PROTOCOL_BOT)
        .cloned();
    if found.is_none()
        && (device_class == MSC_CLASS || interfaces.iter().any(|i| i.class == MSC_CLASS))
    {
        let mut list = String::new();
        for interface in &interfaces {
            if !list.is_empty() {
                list.push_str(", ");
            }
            list.push_str(&format!(
                "if{} {:#04x}/{:#04x}/{:#04x}",
                interface.number, interface.class, interface.subclass, interface.protocol
            ));
        }
        bootlog::log(&format!(
            "USB: mass storage at addr {}: no BOT interface, interfaces [{}]\n",
            target.address, list
        ));
    }
    Ok(found)
}

fn inquiry(
    host: &mut dyn UsbHost,
    storage: &Storage,
    budget: Budget,
    recovery: Recovery,
) -> Result<String, UsbError> {
    let mut data = [0u8; INQUIRY_BYTES];
    let mut cdb = [0u8; 6];
    cdb[0] = SCSI_INQUIRY;
    cdb[4] = INQUIRY_BYTES as u8;
    let mut phase = Phase::In(&mut data);
    bot(host, storage, &mut cdb, 6, &mut phase, budget, recovery)?;

    let mut model = String::from(trim_ascii(&data[8..16]));
    let product = trim_ascii(&data[16..32]);
    if !product.is_empty() {
        if !model.is_empty() {
            model.push(' ');
        }
        model.push_str(&product);
    }
    if model.is_empty() {
        Ok(String::from("USB storage"))
    } else {
        Ok(model)
    }
}

fn capacity(
    host: &mut dyn UsbHost,
    storage: &Storage,
    budget: Budget,
    recovery: Recovery,
) -> Result<u32, UsbError> {
    let mut cdb = [0u8; 10];
    cdb[0] = SCSI_READ_CAPACITY;
    let mut last_error = UsbError::Timeout;
    let attempts = recovery.capacity_attempts();
    for attempt in 0..attempts {
        if budget.expired() {
            bootlog::log(&format!(
                "USB: msc addr {}: budget exhausted at READ CAPACITY\n",
                storage.target.address
            ));
            return Err(last_error);
        }
        let mut data = [0u8; CAPACITY_BYTES];
        let mut phase = Phase::In(&mut data);
        match bot(host, storage, &mut cdb, 10, &mut phase, budget, recovery) {
            Ok(()) => {
                let last_lba = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                let block = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                if block != SECTOR_SIZE as u32 {
                    bootlog::log(&format!(
                        "USB: mass storage at addr {}: block size {} unsupported\n",
                        storage.target.address, block
                    ));
                    return Err(UsbError::Unsupported);
                }
                if last_lba == u32::MAX {
                    bootlog::log(&format!(
                        "USB: mass storage at addr {}: invalid last LBA {:#x}\n",
                        storage.target.address, last_lba
                    ));
                    return Err(UsbError::Unsupported);
                }
                return Ok(last_lba + 1);
            }
            Err(error) => last_error = error,
        }
        if attempt + 1 < attempts {
            let mut ready = [0u8; 6];
            ready[0] = SCSI_TEST_UNIT_READY;
            let mut phase = Phase::None;
            if let Err(error) = bot(host, storage, &mut ready, 6, &mut phase, budget, recovery) {
                last_error = error;
            }
            super::delay_ms(CAPACITY_RETRY_MS);
        }
    }
    bootlog::log(&format!(
        "USB: mass storage at addr {}: READ CAPACITY failed ({:?})\n",
        storage.target.address, last_error
    ));
    Err(last_error)
}

fn block_cdb(opcode: u8, lba: u32, count: u16) -> [u8; 10] {
    let mut cdb = [0u8; 10];
    cdb[0] = opcode;
    cdb[2] = (lba >> 24) as u8;
    cdb[3] = (lba >> 16) as u8;
    cdb[4] = (lba >> 8) as u8;
    cdb[5] = lba as u8;
    cdb[7] = (count >> 8) as u8;
    cdb[8] = count as u8;
    cdb
}

fn bot(
    host: &mut dyn UsbHost,
    storage: &Storage,
    cdb: &mut [u8],
    cdb_len: u8,
    phase: &mut Phase<'_>,
    budget: Budget,
    recovery: Recovery,
) -> Result<(), UsbError> {
    if !storage.alive() {
        return Err(UsbError::NoDevice);
    }
    let opcode = cdb.first().copied().unwrap_or(0);
    let mut attempt = 1;
    let mut hard = 0;
    let hard_attempts = recovery.hard_attempts();
    let recovery_attempts = recovery.recovery_attempts();
    loop {
        let failure = match bot_once(host, storage, cdb, cdb_len, phase) {
            Ok(()) => return Ok(()),
            Err(failure) => failure,
        };
        log_command_failure(storage, opcode, attempt, failure);
        match failure {
            BotFailure::Status(_) => {
                return condition_recovery(
                    host,
                    storage,
                    cdb,
                    cdb_len,
                    phase,
                    attempt,
                    budget,
                    recovery,
                );
            }
            BotFailure::Transport(stage, error) => {
                if !retryable(error) && !matches!(error, UsbError::Halted) {
                    return Err(error);
                }
                hard += 1;
                if !settle(host, storage, stage_label(stage), recovery_attempts, budget) {
                    if recovery == Recovery::Full {
                        storage.mark_dead();
                    }
                    return Err(error);
                }
                if hard >= hard_attempts || budget.expired() || attempt >= COMMAND_ATTEMPTS {
                    return Err(error);
                }
            }
        }
        attempt += 1;
    }
}

fn condition_recovery(
    host: &mut dyn UsbHost,
    storage: &Storage,
    cdb: &mut [u8],
    cdb_len: u8,
    phase: &mut Phase<'_>,
    attempt: u32,
    budget: Budget,
    recovery: Recovery,
) -> Result<(), UsbError> {
    let Some((key, code)) = request_sense(host, storage) else {
        bootlog::log(&format!(
            "USB: msc addr {}: request sense failed, resetting\n",
            storage.target.address
        ));
        if !settle(
            host,
            storage,
            "sense failed",
            recovery.recovery_attempts(),
            budget,
        ) {
            if recovery == Recovery::Full {
                storage.mark_dead();
            }
            return Err(UsbError::NoDevice);
        }
        return retry_command(host, storage, cdb, cdb_len, phase, attempt, budget, recovery);
    };
    bootlog::log(&format!(
        "USB: msc addr {}: sense {:#04x}/{:#04x}\n",
        storage.target.address, key, code
    ));
    if key != SENSE_UNIT_ATTENTION && key != SENSE_NOT_READY {
        if key == SENSE_ILLEGAL_REQUEST {
            storage.no_flush.store(true, Ordering::Relaxed);
        }
        return Err(UsbError::Halted);
    }
    retry_command(host, storage, cdb, cdb_len, phase, attempt, budget, recovery)
}

fn retry_command(
    host: &mut dyn UsbHost,
    storage: &Storage,
    cdb: &mut [u8],
    cdb_len: u8,
    phase: &mut Phase<'_>,
    attempt: u32,
    budget: Budget,
    recovery: Recovery,
) -> Result<(), UsbError> {
    let opcode = cdb.first().copied().unwrap_or(0);
    if !storage.alive() {
        return Err(UsbError::NoDevice);
    }
    match bot_once(host, storage, cdb, cdb_len, phase) {
        Ok(()) => Ok(()),
        Err(failure) => {
            log_command_failure(storage, opcode, attempt + 1, failure);
            let error = failure.error();
            if matches!(failure, BotFailure::Transport(_, _))
                && !settle(
                    host,
                    storage,
                    "retry",
                    recovery.recovery_attempts(),
                    budget,
                )
                && recovery == Recovery::Full
            {
                storage.mark_dead();
            }
            Err(error)
        }
    }
}

fn request_sense(host: &mut dyn UsbHost, storage: &Storage) -> Option<(u8, u8)> {
    let mut data = [0u8; SENSE_BYTES];
    let mut cdb = [0u8; 6];
    cdb[0] = SCSI_REQUEST_SENSE;
    cdb[4] = SENSE_BYTES as u8;
    let mut phase = Phase::In(&mut data);
    bot_once(host, storage, &mut cdb, 6, &mut phase).ok()?;
    Some((data[2] & 0x0f, data[12]))
}

fn retryable(error: UsbError) -> bool {
    matches!(error, UsbError::Transaction | UsbError::Timeout)
}

fn log_command_failure(storage: &Storage, opcode: u8, attempt: u32, failure: BotFailure) {
    let detail = match failure {
        BotFailure::Status(status) => format!("status {}", status),
        BotFailure::Transport(_, error) => format!("{:?}", error),
    };
    bootlog::log(&format!(
        "USB: msc addr {}: command {:#04x} attempt {} stage={} failed ({})\n",
        storage.target.address,
        opcode,
        attempt,
        stage_label(failure.stage()),
        detail
    ));
    events::record(
        EventKind::Storage,
        storage.host as u8,
        Some(storage.location),
        storage.target.address,
        stage_label(failure.stage()),
        EventData::Failed(failure.error()),
    );
}

fn stage_label(stage: Stage) -> &'static str {
    match stage {
        Stage::Cbw => "cbw",
        Stage::Data => "data",
        Stage::Csw => "csw",
    }
}

fn bot_once(
    host: &mut dyn UsbHost,
    storage: &Storage,
    cdb: &mut [u8],
    cdb_len: u8,
    phase: &mut Phase<'_>,
) -> Result<(), BotFailure> {
    if !storage.alive() {
        return Err(bot_failure(Stage::Cbw, UsbError::NoDevice));
    }
    let tag = NEXT_TAG.fetch_add(1, Ordering::Relaxed);
    let dir_in = matches!(phase, Phase::In(_));
    let length = match phase {
        Phase::None => 0,
        Phase::In(buffer) => buffer.len(),
        Phase::Out(buffer) => buffer.len(),
    } as u32;

    let mut cbw = [0u8; CBW_SIZE];
    cbw[0..4].copy_from_slice(&CBW_SIGNATURE.to_le_bytes());
    cbw[4..8].copy_from_slice(&tag.to_le_bytes());
    cbw[8..12].copy_from_slice(&length.to_le_bytes());
    cbw[12] = if dir_in { CBW_FLAG_IN } else { 0 };
    cbw[13] = 0;
    cbw[14] = cdb_len;
    let copy_len = cdb.len().min(cbw.len() - 15);
    cbw[15..15 + copy_len].copy_from_slice(&cdb[..copy_len]);

    let written = host
        .bulk_out(storage.out_pipe, &cbw)
        .map_err(|error| bot_failure(Stage::Cbw, error))?;
    if written != CBW_SIZE {
        return Err(bot_failure(Stage::Cbw, UsbError::Transaction));
    }

    if let Err(failure) = data_stage(host, storage, phase) {
        return match failure {
            BotFailure::Transport(Stage::Data, UsbError::Halted) => {
                data_stall(host, storage, tag, dir_in)
            }
            other => Err(other),
        };
    }

    read_csw(host, storage, tag)
}

fn data_stage(
    host: &mut dyn UsbHost,
    storage: &Storage,
    phase: &mut Phase<'_>,
) -> Result<(), BotFailure> {
    match phase {
        Phase::In(buffer) => {
            let transferred = host
                .bulk_in(storage.in_pipe, buffer)
                .map_err(|error| bot_failure(Stage::Data, error))?;
            if transferred != buffer.len() {
                return Err(bot_failure(Stage::Data, UsbError::Transaction));
            }
        }
        Phase::Out(buffer) => {
            let transferred = host
                .bulk_out(storage.out_pipe, buffer)
                .map_err(|error| bot_failure(Stage::Data, error))?;
            if transferred != buffer.len() {
                return Err(bot_failure(Stage::Data, UsbError::Transaction));
            }
        }
        Phase::None => {}
    }
    Ok(())
}

fn data_stall(
    host: &mut dyn UsbHost,
    storage: &Storage,
    tag: u32,
    dir_in: bool,
) -> Result<(), BotFailure> {
    let (endpoint, pipe, label) = if dir_in {
        (storage.in_endpoint, storage.in_pipe, "in")
    } else {
        (storage.out_endpoint, storage.out_pipe, "out")
    };
    let cleared = clear_halt(host, storage, endpoint, pipe);
    match read_csw(host, storage, tag) {
        Err(BotFailure::Status(status)) => {
            bootlog::log(&format!(
                "USB: msc addr {}: clear halt (data) {}={}, csw status {}\n",
                storage.target.address, label, cleared_label(cleared), status
            ));
            Err(BotFailure::Status(status))
        }
        Err(failure) => {
            bootlog::log(&format!(
                "USB: msc addr {}: clear halt (data) {}={}, csw unavailable\n",
                storage.target.address,
                label,
                cleared_label(cleared)
            ));
            Err(failure)
        }
        Ok(()) => {
            bootlog::log(&format!(
                "USB: msc addr {}: clear halt (data) {}={}, csw passed but data short\n",
                storage.target.address,
                label,
                cleared_label(cleared)
            ));
            Err(bot_failure(Stage::Data, UsbError::Transaction))
        }
    }
}

fn read_csw(host: &mut dyn UsbHost, storage: &Storage, tag: u32) -> Result<(), BotFailure> {
    match csw_once(host, storage, tag) {
        Err(BotFailure::Transport(Stage::Csw, UsbError::Halted)) => {
            let cleared = clear_halt(host, storage, storage.in_endpoint, storage.in_pipe);
            bootlog::log(&format!(
                "USB: msc addr {}: clear halt (csw) in={}, reading csw again\n",
                storage.target.address,
                cleared_label(cleared)
            ));
            csw_once(host, storage, tag)
        }
        other => other,
    }
}

fn csw_once(host: &mut dyn UsbHost, storage: &Storage, tag: u32) -> Result<(), BotFailure> {
    let mut csw = [0u8; CSW_SIZE];
    let received = host
        .bulk_in(storage.in_pipe, &mut csw)
        .map_err(|error| bot_failure(Stage::Csw, error))?;
    if received != CSW_SIZE {
        return Err(bot_failure(Stage::Csw, UsbError::Transaction));
    }
    let signature = u32::from_le_bytes([csw[0], csw[1], csw[2], csw[3]]);
    let csw_tag = u32::from_le_bytes([csw[4], csw[5], csw[6], csw[7]]);
    if signature != CSW_SIGNATURE || csw_tag != tag {
        return Err(bot_failure(Stage::Csw, UsbError::Transaction));
    }
    match csw[12] {
        CSW_STATUS_PASSED => Ok(()),
        CSW_STATUS_FAILED => Err(BotFailure::Status(csw[12])),
        CSW_STATUS_PHASE => Err(bot_failure(Stage::Csw, UsbError::Transaction)),
        _ => Err(bot_failure(Stage::Csw, UsbError::Transaction)),
    }
}

fn clear_halt(host: &mut dyn UsbHost, storage: &Storage, endpoint: u8, pipe: u8) -> bool {
    let feature = host.control_write(storage.target, SetupPacket::clear_endpoint_halt(endpoint));
    let abort = host.abort_pipe(pipe);
    feature.is_ok() && abort.is_ok()
}

fn cleared_label(cleared: bool) -> &'static str {
    if cleared {
        "ok"
    } else {
        "failed"
    }
}

fn bot_failure(stage: Stage, error: UsbError) -> BotFailure {
    BotFailure::Transport(stage, error)
}

fn settle(
    host: &mut dyn UsbHost,
    storage: &Storage,
    reason: &str,
    attempts: u32,
    budget: Budget,
) -> bool {
    let target = storage.target;
    for attempt in 1..=attempts {
        let abort_out = host.abort_pipe(storage.out_pipe);
        let abort_in = host.abort_pipe(storage.in_pipe);
        let reset = host.control_write(
            target,
            SetupPacket::class_out_interface(BULK_ONLY_RESET, 0, storage.interface as u16),
        );
        let clear_in = reset.and_then(|_| {
            host.control_write(target, SetupPacket::clear_endpoint_halt(storage.in_endpoint))
        });
        let clear_out = clear_in.and_then(|_| {
            host.control_write(target, SetupPacket::clear_endpoint_halt(storage.out_endpoint))
        });
        host.reset_toggle(storage.in_pipe);
        host.reset_toggle(storage.out_pipe);
        bootlog::log(&format!(
            "USB: msc addr {}: reset recovery ({}) attempt {}/{} bulk={} halt-in={} halt-out={} pipes={}/{}\n",
            storage.target.address,
            reason,
            attempt,
            attempts,
            outcome(reset),
            outcome(clear_in),
            outcome(clear_out),
            outcome(abort_out),
            outcome(abort_in)
        ));
        let recovered = reset.is_ok()
            && clear_in.is_ok()
            && clear_out.is_ok()
            && abort_out.is_ok()
            && abort_in.is_ok();
        if recovered {
            return true;
        }
        if reset.is_err() || budget.expired() {
            return false;
        }
    }
    false
}

fn outcome(result: Result<(), UsbError>) -> &'static str {
    if result.is_ok() {
        "ok"
    } else {
        "failed"
    }
}

fn trim_ascii(bytes: &[u8]) -> String {
    let mut text = String::new();
    for &byte in bytes {
        text.push(if (0x20..0x7f).contains(&byte) {
            byte as char
        } else {
            ' '
        });
    }
    while text.ends_with(' ') {
        text.pop();
    }
    text
}
