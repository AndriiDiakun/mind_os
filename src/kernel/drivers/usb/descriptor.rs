use alloc::vec::Vec;

use crate::kernel::drivers::usb::device::UsbTarget;
use crate::kernel::drivers::usb::error::UsbError;
use crate::kernel::drivers::usb::host::UsbHost;
use crate::kernel::drivers::usb::protocol::{
    SetupPacket, CONFIG_DESCRIPTOR_HEADER_SIZE, DESCRIPTOR_CONFIGURATION, DESCRIPTOR_ENDPOINT,
    DESCRIPTOR_HID, DESCRIPTOR_HID_REPORT, DESCRIPTOR_INTERFACE, DEVICE_DESCRIPTOR_SIZE,
    ENDPOINT_DESCRIPTOR_SIZE, ENDPOINT_TRANSFER_MASK, INTERFACE_DESCRIPTOR_SIZE,
};

pub struct DeviceDescriptor {
    pub device_class: u8,
    pub vendor_id: u16,
    pub product_id: u16,
}

impl DeviceDescriptor {
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() < DEVICE_DESCRIPTOR_SIZE || data[0] as usize != DEVICE_DESCRIPTOR_SIZE {
            return None;
        }
        Some(Self {
            device_class: data[4],
            vendor_id: u16::from_le_bytes([data[8], data[9]]),
            product_id: u16::from_le_bytes([data[10], data[11]]),
        })
    }
}

pub struct ConfigDescriptor {
    pub num_interfaces: u8,
    pub config_value: u8,
    pub total_length: u16,
}

impl ConfigDescriptor {
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() < CONFIG_DESCRIPTOR_HEADER_SIZE
            || data[0] as usize != CONFIG_DESCRIPTOR_HEADER_SIZE
        {
            return None;
        }
        Some(Self {
            num_interfaces: data[4],
            config_value: data[5],
            total_length: u16::from_le_bytes([data[2], data[3]]),
        })
    }
}

#[derive(Clone, Copy)]
pub struct EndpointDescriptor {
    pub address: u8,
    pub transfer_type: u8,
    pub max_packet: u16,
    pub interval: u8,
}

#[derive(Clone)]
pub struct InterfaceDescriptor {
    pub number: u8,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
    pub report_descriptor_len: u16,
    pub endpoints: Vec<EndpointDescriptor>,
}

pub fn read_config<H: UsbHost + ?Sized>(
    host: &mut H,
    target: UsbTarget,
) -> Result<Vec<u8>, UsbError> {
    let mut header = [0u8; CONFIG_DESCRIPTOR_HEADER_SIZE];
    host.control_read(
        target,
        SetupPacket::get_descriptor(
            DESCRIPTOR_CONFIGURATION,
            0,
            CONFIG_DESCRIPTOR_HEADER_SIZE as u16,
        ),
        &mut header,
    )?;
    let config = ConfigDescriptor::parse(&header).ok_or(UsbError::Buffer)?;

    let length = (config.total_length as usize).min(host.max_transfer());
    if length < CONFIG_DESCRIPTOR_HEADER_SIZE {
        return Err(UsbError::Buffer);
    }
    let mut raw = alloc::vec![0u8; length];
    host.control_read(
        target,
        SetupPacket::get_descriptor(DESCRIPTOR_CONFIGURATION, 0, length as u16),
        &mut raw,
    )?;
    Ok(raw)
}

pub fn parse_interfaces(data: &[u8]) -> Vec<InterfaceDescriptor> {
    let mut interfaces: Vec<InterfaceDescriptor> = Vec::new();
    let mut offset = 0;
    while offset + 2 <= data.len() {
        let length = data[offset] as usize;
        if length < 2 || offset + length > data.len() {
            break;
        }
        let body = &data[offset..offset + length];
        match body[1] {
            DESCRIPTOR_INTERFACE if length >= INTERFACE_DESCRIPTOR_SIZE => {
                interfaces.push(InterfaceDescriptor {
                    number: body[2],
                    class: body[5],
                    subclass: body[6],
                    protocol: body[7],
                    report_descriptor_len: 0,
                    endpoints: Vec::new(),
                });
            }
            DESCRIPTOR_HID if length >= 9 => {
                if let Some(interface) = interfaces.last_mut() {
                    let count = body[5] as usize;
                    for index in 0..count {
                        let at = 6 + index * 3;
                        if at + 3 > length {
                            break;
                        }
                        if body[at] == DESCRIPTOR_HID_REPORT {
                            interface.report_descriptor_len =
                                u16::from_le_bytes([body[at + 1], body[at + 2]]);
                            break;
                        }
                    }
                }
            }
            DESCRIPTOR_ENDPOINT if length >= ENDPOINT_DESCRIPTOR_SIZE => {
                if let Some(interface) = interfaces.last_mut() {
                    interface.endpoints.push(EndpointDescriptor {
                        address: body[2],
                        transfer_type: body[3] & ENDPOINT_TRANSFER_MASK,
                        max_packet: u16::from_le_bytes([body[4], body[5]]) & 0x07ff,
                        interval: body[6],
                    });
                }
            }
            _ => {}
        }
        offset += length;
    }
    interfaces
}
