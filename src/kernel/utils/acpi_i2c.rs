pub const SERIAL_BUS_TAG: u8 = 0x8E;
pub const SERIAL_BUS_I2C: u8 = 0x01;

pub struct SerialBus<'a> {
    pub address: u16,
    pub speed: u32,
    pub source: &'a str,
}

pub fn parse(bytes: &[u8], index: usize) -> Option<SerialBus<'_>> {
    if bytes.get(index)? != &SERIAL_BUS_TAG {
        return None;
    }
    let length = u16::from_le_bytes([*bytes.get(index + 1)?, *bytes.get(index + 2)?]) as usize;
    let data = bytes.get(index + 3..index + 3 + length)?;
    if data.len() < 15 || data[2] != SERIAL_BUS_I2C {
        return None;
    }
    let type_data_length = u16::from_le_bytes([data[7], data[8]]) as usize;
    if type_data_length < 6 {
        return None;
    }
    let source_start = 15usize.checked_add(type_data_length - 6)?;
    if data.len() < source_start {
        return None;
    }
    let speed = u32::from_le_bytes([data[9], data[10], data[11], data[12]]);
    let raw_address = u16::from_le_bytes([data[13], data[14]]);
    let ten_bit = data[4] & 0x01 != 0;
    let address = if ten_bit {
        raw_address & 0x03FF
    } else {
        raw_address & 0x007F
    };
    let source = if data[1] == 0 {
        let tail = &data[source_start..];
        let end = tail.iter().position(|byte| *byte == 0).unwrap_or(tail.len());
        core::str::from_utf8(&tail[..end]).unwrap_or("")
    } else {
        ""
    };
    Some(SerialBus {
        address,
        speed,
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(address: u16, speed: u32, ten_bit: bool, source: &str) -> Vec<u8> {
        let mut data = Vec::new();
        data.push(2);
        data.push(0);
        data.push(SERIAL_BUS_I2C);
        data.push(0);
        data.extend_from_slice(&(ten_bit as u16).to_le_bytes());
        data.push(1);
        data.extend_from_slice(&6u16.to_le_bytes());
        data.extend_from_slice(&speed.to_le_bytes());
        data.extend_from_slice(&address.to_le_bytes());
        data.extend_from_slice(source.as_bytes());
        data.push(0);
        let mut bytes = vec![SERIAL_BUS_TAG];
        bytes.extend_from_slice(&(data.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&data);
        bytes
    }

    #[test]
    fn parses_seven_bit_i2c_device() {
        let bytes = descriptor(0x15, 400_000, false, "\\_SB.PCI0.I2C0");
        let bus = parse(&bytes, 0).expect("descriptor");
        assert_eq!(bus.address, 0x15);
        assert_eq!(bus.speed, 400_000);
        assert_eq!(bus.source, "\\_SB.PCI0.I2C0");
    }

    #[test]
    fn masks_ten_bit_address() {
        let bytes = descriptor(0x02A5, 100_000, true, "I2C1");
        let bus = parse(&bytes, 0).expect("descriptor");
        assert_eq!(bus.address, 0x2A5);
    }

    #[test]
    fn skips_vendor_data() {
        let mut bytes = descriptor(0x2C, 1_000_000, false, "I2C3");
        let length = u16::from_le_bytes([bytes[1], bytes[2]]) as usize;
        bytes[1..3].copy_from_slice(&((length + 2) as u16).to_le_bytes());
        let type_length = 8u16;
        bytes[3 + 7..3 + 9].copy_from_slice(&type_length.to_le_bytes());
        let mut tail = vec![0xAA, 0xBB];
        tail.extend_from_slice(b"I2C3\0");
        bytes.splice(3 + 15..3 + 15, tail);
        let bus = parse(&bytes, 0).expect("descriptor");
        assert_eq!(bus.address, 0x2C);
        assert_eq!(bus.source, "I2C3");
    }

    #[test]
    fn accepts_nonzero_source_index() {
        let mut bytes = descriptor(0x2C, 400_000, false, "I2C3");
        bytes[4] = 1;
        let bus = parse(&bytes, 0).expect("descriptor");
        assert_eq!(bus.address, 0x2C);
        assert_eq!(bus.source, "");
    }

    #[test]
    fn tolerates_invalid_source_text() {
        let mut bytes = descriptor(0x2C, 400_000, false, "I2C3");
        let start = bytes.len() - 5;
        bytes[start] = 0xFF;
        let bus = parse(&bytes, 0).expect("descriptor");
        assert_eq!(bus.address, 0x2C);
        assert_eq!(bus.source, "");
    }

    #[test]
    fn rejects_other_serial_bus_types() {
        let mut bytes = descriptor(0x48, 400_000, false, "SPI1");
        bytes[3 + 2] = 0x02;
        assert!(parse(&bytes, 0).is_none());
    }

    #[test]
    fn rejects_truncated_descriptor() {
        let bytes = descriptor(0x15, 400_000, false, "I2C0");
        for length in 0..bytes.len() {
            let _ = parse(&bytes[..length], 0);
        }
        assert!(parse(&bytes, bytes.len()).is_none());
    }

    #[test]
    fn rejects_short_type_data() {
        let mut bytes = descriptor(0x15, 400_000, false, "I2C0");
        bytes[3 + 7..3 + 9].copy_from_slice(&4u16.to_le_bytes());
        assert!(parse(&bytes, 0).is_none());
    }
}
