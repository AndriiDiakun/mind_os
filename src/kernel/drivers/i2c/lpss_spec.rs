pub const PRIVATE_OFFSET: u64 = 0x200;
pub const CAPS: u64 = 0xFC;
pub const CAPS_TYPE_MASK: u32 = 0x00F0;
pub const CAPS_TYPE_I2C: u32 = 0x00;

pub const CLOCK_GATE: u64 = 0x00;
pub const CLOCK_GATE_ENABLE: u32 = 1 << 0;
pub const RESETS: u64 = 0x04;
pub const RESETS_FUNC: u32 = 0x3;
pub const RESETS_IDMA: u32 = 1 << 2;
pub const RESETS_RELEASE: u32 = RESETS_FUNC | RESETS_IDMA;
pub const REMAP_ADDR: u64 = 0x40;

pub const COMPONENT_TYPE: u64 = 0xFC;

#[derive(Clone, Copy)]
pub struct Caps {
    pub raw: u32,
}

impl Caps {
    pub fn from_raw(raw: u32) -> Self {
        Self { raw }
    }

    pub fn is_i2c(self) -> bool {
        self.raw & CAPS_TYPE_MASK == CAPS_TYPE_I2C
    }

    pub fn device_type(self) -> u32 {
        (self.raw & CAPS_TYPE_MASK) >> 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i2c_type_is_zero() {
        assert!(Caps::from_raw(0x0000_0000).is_i2c());
        assert!(Caps::from_raw(0x0000_0100).is_i2c());
        assert_eq!(Caps::from_raw(0x0000_0100).device_type(), 0);
    }

    #[test]
    fn other_types_are_rejected() {
        assert!(!Caps::from_raw(0x0000_0010).is_i2c());
        assert_eq!(Caps::from_raw(0x0000_0010).device_type(), 1);
        assert!(!Caps::from_raw(0x0000_0020).is_i2c());
        assert_eq!(Caps::from_raw(0x0000_0020).device_type(), 2);
    }

    #[test]
    fn layout_matches_intel_lpss() {
        assert_eq!(PRIVATE_OFFSET, 0x200);
        assert_eq!(RESETS, 0x04);
        assert_eq!(RESETS_RELEASE, 0x7);
        assert_eq!(CLOCK_GATE, 0x00);
        assert_eq!(CLOCK_GATE_ENABLE, 0x1);
        assert_eq!(REMAP_ADDR, 0x40);
        assert_eq!(COMPONENT_TYPE, 0xFC);
    }
}
