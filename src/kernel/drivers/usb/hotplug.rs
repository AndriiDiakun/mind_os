use alloc::boxed::Box;
use alloc::format;
use alloc::vec::Vec;

use crate::kernel::drivers::usb::device::DeviceKey;
use crate::kernel::drivers::usb::events::{self, EventData, EventKind};
use crate::kernel::drivers::usb::host::{PortEvent, PortLocation, UsbHost};
use crate::kernel::drivers::usb::hub;
use crate::kernel::drivers::usb::msc::{self, AttachOutcome};
use crate::kernel::drivers::usb::{
    hid, probe_hid, probe_storage_at, Budget, HOST_SCAN_BUDGET_MS, HOTPLUG_CONTROL_MS,
};
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::{bootlog, timer};

const ATTACH_ATTEMPTS: u32 = 3;
const ATTACH_RETRY_MS: u64 = 300;

#[derive(Clone, Copy)]
struct Pending {
    host: usize,
    location: PortLocation,
    attempts: u32,
    due: u64,
    replug: bool,
}

static PENDING: SpinMutex<Vec<Pending>> = SpinMutex::new(Vec::new());

pub fn poll(hosts: &mut [Box<dyn UsbHost>]) -> bool {
    let mut removed: Vec<(usize, PortLocation)> = Vec::new();
    let mut attached: Vec<(usize, PortLocation)> = Vec::new();
    for (index, host) in hosts.iter_mut().enumerate() {
        host.set_budget(Budget::after(HOST_SCAN_BUDGET_MS));
        host.poll_ports(&mut |event| match event {
            PortEvent::Removed { location } => removed.push((index, location)),
            PortEvent::Attached { location } => attached.push((index, location)),
        });
    }
    let mut changed = !removed.is_empty() || !attached.is_empty();
    for (index, location) in removed {
        forget(index, location);
        let (bus, device, function) = hosts[index].location();
        let name = hosts[index].name();
        let released: Vec<DeviceKey> = hosts[index].release_port(location);
        if released.is_empty() {
            continue;
        }
        bootlog::log(&format!(
            "USB: {} {:02x}:{:02x}.{} {}: removed, {} device(s) released\n",
            name,
            bus,
            device,
            function,
            location.label(),
            released.len()
        ));
        events::record(
            EventKind::Detach,
            index as u8,
            Some(location),
            0,
            "released",
            EventData::Count(released.len() as u32),
        );
        hid::detach(hosts, &released);
        msc::detach(hosts, &released);
    }
    let hid_synced = hid::sync(hosts);
    let msc_synced = msc::sync(hosts);
    for (index, location) in attached {
        let (bus, device, function) = hosts[index].location();
        let name = hosts[index].name();
        bootlog::log(&format!(
            "USB: {} {:02x}:{:02x}.{} {}: attached, scanning\n",
            name,
            bus,
            device,
            function,
            location.label()
        ));
        events::record(
            EventKind::Attach,
            index as u8,
            Some(location),
            0,
            "port",
            EventData::None,
        );
        enqueue(index, location);
    }
    if run_pending(hosts) {
        changed = true;
    }
    changed || hid_synced || msc_synced
}

fn enqueue(host: usize, location: PortLocation) {
    let mut pending = PENDING.lock();
    if pending
        .iter()
        .any(|job| job.host == host && job.location == location)
    {
        return;
    }
    pending.push(Pending {
        host,
        location,
        attempts: 1,
        due: timer::uptime_ms(),
        replug: false,
    });
}

fn forget(host: usize, location: PortLocation) {
    let mut pending = PENDING.lock();
    pending.retain(|job| {
        job.host != host
            || job.location.root_port != location.root_port
            || !location.path.is_prefix_of(job.location.path)
    });
}

fn schedule(job: Pending, now: u64) {
    let mut pending = PENDING.lock();
    if pending
        .iter()
        .any(|item| item.host == job.host && item.location == job.location)
    {
        return;
    }
    pending.push(Pending {
        attempts: job.attempts + 1,
        due: now.saturating_add(ATTACH_RETRY_MS),
        replug: true,
        ..job
    });
}

fn run_pending(hosts: &mut [Box<dyn UsbHost>]) -> bool {
    let now = timer::uptime_ms();
    let job = {
        let mut pending = PENDING.lock();
        match pending.iter().position(|job| job.due <= now) {
            Some(position) => pending.remove(position),
            None => return false,
        }
    };
    if job.host >= hosts.len() {
        return false;
    }
    let step = if job.replug { "replug" } else { "probe" };
    let started = timer::uptime_ms();
    let outcome = if job.replug {
        replug(hosts, job.host, job.location)
    } else {
        enumerate(hosts, job.host, job.location)
    };
    let elapsed = timer::uptime_ms().saturating_sub(started);
    bootlog::log(&format!(
        "USB: {} {}: {} attempt {}/{} in {} ms\n",
        hosts[job.host].name(),
        job.location.label(),
        step,
        job.attempts,
        ATTACH_ATTEMPTS,
        elapsed
    ));
    let data = match outcome {
        AttachOutcome::Attached => EventData::Ok,
        AttachOutcome::Ignored => EventData::None,
        AttachOutcome::Failed(error) => EventData::Failed(error),
    };
    events::record(
        EventKind::Attach,
        job.host as u8,
        Some(job.location),
        0,
        step,
        data,
    );
    match outcome {
        AttachOutcome::Attached => {
            events::record(
                EventKind::Attach,
                job.host as u8,
                Some(job.location),
                0,
                "scanned",
                EventData::Millis(elapsed as u32),
            );
            true
        }
        AttachOutcome::Ignored => false,
        AttachOutcome::Failed(error) => {
            if job.attempts >= ATTACH_ATTEMPTS {
                bootlog::log(&format!(
                    "USB: {} {}: giving up after {} attempt(s) ({:?})\n",
                    hosts[job.host].name(),
                    job.location.label(),
                    job.attempts,
                    error
                ));
                events::record(
                    EventKind::Attach,
                    job.host as u8,
                    Some(job.location),
                    0,
                    "give-up",
                    EventData::Failed(error),
                );
            } else {
                schedule(job, now);
            }
            false
        }
    }
}

fn enumerate(
    hosts: &mut [Box<dyn UsbHost>],
    host_index: usize,
    location: PortLocation,
) -> AttachOutcome {
    let budget = Budget::after(HOST_SCAN_BUDGET_MS).control_sliced(HOTPLUG_CONTROL_MS);
    hosts[host_index].set_budget(budget);
    hosts[host_index].rescan_ports(&mut || {});
    hub::rescan(hosts[host_index].as_mut(), budget, &mut || {});
    probe_hid(hosts, &mut || {});
    probe_storage_at(hosts, host_index, location)
}

fn replug(
    hosts: &mut [Box<dyn UsbHost>],
    host_index: usize,
    location: PortLocation,
) -> AttachOutcome {
    let released = hosts[host_index].release_port(location);
    if !released.is_empty() {
        bootlog::log(&format!(
            "USB: {} {}: replug, {} device(s) released\n",
            hosts[host_index].name(),
            location.label(),
            released.len()
        ));
        events::record(
            EventKind::Detach,
            host_index as u8,
            Some(location),
            0,
            "replug",
            EventData::Count(released.len() as u32),
        );
        hid::detach(hosts, &released);
        msc::detach(hosts, &released);
    }
    enumerate(hosts, host_index, location)
}
