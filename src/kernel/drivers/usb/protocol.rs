pub const REQUEST_GET_STATUS: u8 = 0x00;
pub const REQUEST_CLEAR_FEATURE: u8 = 0x01;
pub const REQUEST_SET_FEATURE: u8 = 0x03;
pub const REQUEST_GET_IDLE: u8 = 0x02;
pub const REQUEST_SET_ADDRESS: u8 = 0x05;
pub const REQUEST_GET_DESCRIPTOR: u8 = 0x06;
pub const REQUEST_SET_CONFIGURATION: u8 = 0x09;
pub const REQUEST_SET_REPORT: u8 = 0x09;
pub const REQUEST_SET_IDLE: u8 = 0x0A;
pub const REQUEST_SET_PROTOCOL: u8 = 0x0B;

pub const REQUEST_DIR_DEVICE_TO_HOST: u8 = 0x80;
pub const REQUEST_DIR_HOST_TO_DEVICE: u8 = 0x00;
pub const REQUEST_TYPE_CLASS: u8 = 0x20;
pub const REQUEST_TYPE_OTHER: u8 = 0x03;
pub const REQUEST_TYPE_INTERFACE: u8 = 0x01;
pub const REQUEST_TYPE_ENDPOINT: u8 = 0x02;
pub const FEATURE_ENDPOINT_HALT: u16 = 0x0000;
pub const REPORT_TYPE_OUTPUT: u16 = 0x0200;

pub const DESCRIPTOR_DEVICE: u8 = 1;
pub const DESCRIPTOR_CONFIGURATION: u8 = 2;
pub const DESCRIPTOR_INTERFACE: u8 = 4;
pub const DESCRIPTOR_ENDPOINT: u8 = 5;
pub const DESCRIPTOR_HID: u8 = 0x21;
pub const DESCRIPTOR_HID_REPORT: u8 = 0x22;
pub const DESCRIPTOR_HUB: u8 = 0x29;

pub const DEVICE_DESCRIPTOR_SIZE: usize = 18;
pub const CONFIG_DESCRIPTOR_HEADER_SIZE: usize = 9;
pub const INTERFACE_DESCRIPTOR_SIZE: usize = 9;
pub const ENDPOINT_DESCRIPTOR_SIZE: usize = 7;
pub const ENDPOINT_DIR_IN: u8 = 0x80;
pub const ENDPOINT_TRANSFER_MASK: u8 = 0x03;
pub const ENDPOINT_TRANSFER_INTERRUPT: u8 = 3;
pub const ENDPOINT_TRANSFER_BULK: u8 = 2;
pub const SETUP_PACKET_SIZE: usize = 8;
pub const MAX_DEVICE_ADDRESS: u8 = 127;
pub const ENUMERATION_SETTLE_MS: u64 = 20;

#[derive(Debug, Clone, Copy)]
pub struct SetupPacket {
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
}

impl SetupPacket {
    fn new(request_type: u8, request: u8, value: u16, index: u16, length: u16) -> Self {
        Self {
            request_type,
            request,
            value,
            index,
            length,
        }
    }

    pub fn get_descriptor(descriptor: u8, index: u8, length: u16) -> Self {
        Self::new(
            REQUEST_DIR_DEVICE_TO_HOST,
            REQUEST_GET_DESCRIPTOR,
            (descriptor as u16) << 8,
            index as u16,
            length,
        )
    }

    pub fn set_address(address: u8) -> Self {
        Self::new(
            REQUEST_DIR_HOST_TO_DEVICE,
            REQUEST_SET_ADDRESS,
            address as u16,
            0,
            0,
        )
    }

    pub fn set_configuration(config: u8) -> Self {
        Self::new(
            REQUEST_DIR_HOST_TO_DEVICE,
            REQUEST_SET_CONFIGURATION,
            config as u16,
            0,
            0,
        )
    }

    pub fn class_in_device(request: u8, value: u16, index: u16, length: u16) -> Self {
        Self::new(
            REQUEST_DIR_DEVICE_TO_HOST | REQUEST_TYPE_CLASS,
            request,
            value,
            index,
            length,
        )
    }

    pub fn class_in_other(request: u8, value: u16, index: u16, length: u16) -> Self {
        Self::new(
            REQUEST_DIR_DEVICE_TO_HOST | REQUEST_TYPE_CLASS | REQUEST_TYPE_OTHER,
            request,
            value,
            index,
            length,
        )
    }

    pub fn class_in_interface(request: u8, value: u16, index: u16, length: u16) -> Self {
        Self::new(
            REQUEST_DIR_DEVICE_TO_HOST | REQUEST_TYPE_CLASS | REQUEST_TYPE_INTERFACE,
            request,
            value,
            index,
            length,
        )
    }

    pub fn class_out_other(request: u8, value: u16, index: u16) -> Self {
        Self::new(
            REQUEST_TYPE_CLASS | REQUEST_TYPE_OTHER,
            request,
            value,
            index,
            0,
        )
    }

    pub fn class_out_interface(request: u8, value: u16, index: u16) -> Self {
        Self::new(
            REQUEST_TYPE_CLASS | REQUEST_TYPE_INTERFACE,
            request,
            value,
            index,
            0,
        )
    }

    pub fn set_report(interface: u16, length: u16) -> Self {
        Self::new(
            REQUEST_TYPE_CLASS | REQUEST_TYPE_INTERFACE,
            REQUEST_SET_REPORT,
            REPORT_TYPE_OUTPUT,
            interface,
            length,
        )
    }

    pub fn clear_endpoint_halt(endpoint: u8) -> Self {
        Self::new(
            REQUEST_DIR_HOST_TO_DEVICE | REQUEST_TYPE_ENDPOINT,
            REQUEST_CLEAR_FEATURE,
            FEATURE_ENDPOINT_HALT,
            endpoint as u16,
            0,
        )
    }

    pub fn encode(&self) -> [u8; SETUP_PACKET_SIZE] {
        [
            self.request_type,
            self.request,
            self.value as u8,
            (self.value >> 8) as u8,
            self.index as u8,
            (self.index >> 8) as u8,
            self.length as u8,
            (self.length >> 8) as u8,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_report_targets_interface_output_buffer() {
        let encoded = SetupPacket::set_report(3, 1).encode();
        assert_eq!(encoded, [0x21, 0x09, 0x00, 0x02, 0x03, 0x00, 0x01, 0x00]);
    }

    #[test]
    fn set_report_keeps_value_and_length_in_little_endian() {
        let encoded = SetupPacket::set_report(0x0102, 0x0304).encode();
        assert_eq!(encoded[2], 0x00);
        assert_eq!(encoded[3], 0x02);
        assert_eq!(encoded[4], 0x02);
        assert_eq!(encoded[5], 0x01);
        assert_eq!(encoded[6], 0x04);
        assert_eq!(encoded[7], 0x03);
    }
}
