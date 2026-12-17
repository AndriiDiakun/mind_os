use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::drivers::usb::{events, hid, msc};
use crate::kernel::fs::VfsManager;

pub fn report(vfs: &VfsManager) -> Vec<String> {
    let mut lines = Vec::new();
    let hosts = super::HOSTS.lock();
    lines.push(format!("USB hosts: {}", hosts.len()));
    for (index, host) in hosts.iter().enumerate() {
        let (bus, device, function) = host.location();
        lines.push(format!(
            "[{}] {} {:02x}:{:02x}.{} {}",
            index,
            host.name(),
            bus,
            device,
            function,
            host.summary()
        ));
        host.diagnostics(&mut |line| lines.push(format!("  {}", line)));
        for entry in host.devices() {
            lines.push(format!(
                "  dev {} {} vid {:04x} pid {:04x} class {:02x} port {} path {:x}",
                entry.address,
                entry.speed.name(),
                entry.vendor_id,
                entry.product_id,
                entry.device_class,
                entry.root_port,
                entry.path().encode()
            ));
        }
    }
    drop(hosts);

    msc::diagnostics(&mut |line| lines.push(format!("  {}", line)));
    let (keyboards, mice) = hid::counts();
    lines.push(format!("HID: keyboards {}, mice {}", keyboards, mice));
    lines.push(format!(
        "VFS: {} drive(s), boot {:?}",
        vfs.drives().len(),
        vfs.boot_drive_id()
    ));
    for drive in vfs.drives() {
        lines.push(format!(
            "  drive {}: online {} removable {}",
            (b'A' + drive.id() % 26) as char,
            drive.is_online() as u8,
            drive.is_removable() as u8
        ));
    }

    lines.push(format!("Recent events: {}", events::count()));
    for event in events::recent(24) {
        lines.push(format!("  {}", event.line()));
    }
    lines
}
