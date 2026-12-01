use alloc::format;

use crate::kernel::drivers::usb::delay_ms;
use crate::kernel::drivers::usb::descriptor::{ConfigDescriptor, DeviceDescriptor};
use crate::kernel::drivers::usb::device::{
    DevicePlacement, DeviceSpeed, HubRoute, UsbDevice, UsbTarget,
};
use crate::kernel::drivers::usb::error::UsbError;
use crate::kernel::drivers::usb::host::UsbHost;
use crate::kernel::drivers::usb::protocol::{
    SetupPacket, CONFIG_DESCRIPTOR_HEADER_SIZE, DESCRIPTOR_CONFIGURATION, DESCRIPTOR_DEVICE,
    DEVICE_DESCRIPTOR_SIZE, ENUMERATION_SETTLE_MS,
};
use crate::kernel::utils::bootlog;

fn stage<T>(address: u8, name: &str, result: Result<T, UsbError>) -> Result<T, UsbError> {
    if let Err(error) = &result {
        bootlog::log(&format!(
            "USB: enumeration addr {}: {} failed: {:?}\n",
            address, name, error
        ));
    }
    result
}

pub fn enumerate<H: UsbHost + ?Sized>(
    host: &mut H,
    speed: DeviceSpeed,
    route: Option<HubRoute>,
    root_port: u8,
) -> Result<UsbDevice, UsbError> {
    let mut assigned = None;
    let result = enumerate_assigned(host, speed, route, root_port, &mut assigned);
    if result.is_err() {
        if let Some(address) = assigned {
            host.drop_address(address);
        }
    }
    result
}

fn enumerate_assigned<H: UsbHost + ?Sized>(
    host: &mut H,
    speed: DeviceSpeed,
    route: Option<HubRoute>,
    root_port: u8,
    assigned: &mut Option<u8>,
) -> Result<UsbDevice, UsbError> {
    let placement = DevicePlacement {
        speed,
        route,
        root_port,
    };
    let mut target = UsbTarget::new(0, speed, speed.initial_packet_size(), route);
    let mut head = [0u8; 8];
    let sets_address = host.sends_set_address();

    if sets_address {
        stage(
            target.address,
            "device descriptor (8)",
            host.control_read(
                target,
                SetupPacket::get_descriptor(DESCRIPTOR_DEVICE, 0, 8),
                &mut head,
            ),
        )?;
    }

    let address = stage(
        target.address,
        "address assignment",
        host.allocate_address(placement),
    )?;
    *assigned = Some(address);
    target.address = address;

    if sets_address {
        let mut unaddressed = target;
        unaddressed.address = 0;
        stage(
            0,
            "set address",
            host.control_write(unaddressed, SetupPacket::set_address(address)),
        )?;
        delay_ms(ENUMERATION_SETTLE_MS);
    } else {
        delay_ms(ENUMERATION_SETTLE_MS);
        stage(
            target.address,
            "device descriptor (8)",
            host.control_read(
                target,
                SetupPacket::get_descriptor(DESCRIPTOR_DEVICE, 0, 8),
                &mut head,
            ),
        )?;
    }

    target.max_packet = speed.endpoint_zero_packet(head[7]);
    if !sets_address {
        host.set_endpoint_zero_mps(target)?;
        delay_ms(ENUMERATION_SETTLE_MS);
    }

    let mut raw = [0u8; DEVICE_DESCRIPTOR_SIZE];
    stage(
        target.address,
        "device descriptor",
        host.control_read(
            target,
            SetupPacket::get_descriptor(DESCRIPTOR_DEVICE, 0, DEVICE_DESCRIPTOR_SIZE as u16),
            &mut raw,
        ),
    )?;
    let descriptor = DeviceDescriptor::parse(&raw).ok_or(UsbError::NoDevice)?;

    let mut header = [0u8; CONFIG_DESCRIPTOR_HEADER_SIZE];
    stage(
        target.address,
        "config header",
        host.control_read(
            target,
            SetupPacket::get_descriptor(
                DESCRIPTOR_CONFIGURATION,
                0,
                CONFIG_DESCRIPTOR_HEADER_SIZE as u16,
            ),
            &mut header,
        ),
    )?;
    let config = ConfigDescriptor::parse(&header).ok_or(UsbError::NoDevice)?;

    let limit = host.max_transfer().max(CONFIG_DESCRIPTOR_HEADER_SIZE);
    let full_length = (config.total_length as usize).min(limit);
    let mut full = alloc::vec![0u8; full_length];
    stage(
        target.address,
        "config descriptor",
        host.control_read(
            target,
            SetupPacket::get_descriptor(DESCRIPTOR_CONFIGURATION, 0, full_length as u16),
            &mut full,
        ),
    )?;
    let parsed = ConfigDescriptor::parse(&full).ok_or(UsbError::NoDevice)?;

    stage(
        target.address,
        "set configuration",
        host.control_write(target, SetupPacket::set_configuration(parsed.config_value)),
    )?;

    let device = UsbDevice {
        address,
        speed,
        vendor_id: descriptor.vendor_id,
        product_id: descriptor.product_id,
        device_class: descriptor.device_class,
        max_packet_size0: target.max_packet,
        config_value: parsed.config_value,
        num_interfaces: parsed.num_interfaces,
        route,
        root_port,
    };
    host.register(device);
    *assigned = None;
    Ok(device)
}
