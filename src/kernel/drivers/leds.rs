pub const PS2_SCROLL: u8 = 0x01;
pub const PS2_NUM: u8 = 0x02;
pub const PS2_CAPS: u8 = 0x04;

pub const USB_NUM: u8 = 0x01;
pub const USB_CAPS: u8 = 0x02;
pub const USB_SCROLL: u8 = 0x04;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Leds {
    caps: bool,
    num: bool,
    scroll: bool,
}

impl Leds {
    pub const fn new() -> Self {
        Self {
            caps: false,
            num: false,
            scroll: false,
        }
    }

    pub fn caps(&self) -> bool {
        self.caps
    }

    pub fn num(&self) -> bool {
        self.num
    }

    pub fn toggle_caps(&mut self) -> bool {
        self.caps = !self.caps;
        self.caps
    }

    pub fn toggle_num(&mut self) -> bool {
        self.num = !self.num;
        self.num
    }

    pub fn toggle_scroll(&mut self) -> bool {
        self.scroll = !self.scroll;
        self.scroll
    }

    pub fn ps2_byte(&self) -> u8 {
        let mut byte = 0;
        if self.scroll {
            byte |= PS2_SCROLL;
        }
        if self.num {
            byte |= PS2_NUM;
        }
        if self.caps {
            byte |= PS2_CAPS;
        }
        byte
    }

    pub fn usb_byte(&self) -> u8 {
        let mut byte = 0;
        if self.num {
            byte |= USB_NUM;
        }
        if self.caps {
            byte |= USB_CAPS;
        }
        if self.scroll {
            byte |= USB_SCROLL;
        }
        byte
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_state_has_no_leds() {
        let leds = Leds::new();
        assert!(!leds.caps());
        assert_eq!(leds.ps2_byte(), 0);
        assert_eq!(leds.usb_byte(), 0);
    }

    #[test]
    fn ps2_byte_orders_scroll_num_caps() {
        let mut leds = Leds::new();
        leds.toggle_scroll();
        assert_eq!(leds.ps2_byte(), 0x01);
        leds.toggle_num();
        assert_eq!(leds.ps2_byte(), 0x03);
        leds.toggle_caps();
        assert_eq!(leds.ps2_byte(), 0x07);
    }

    #[test]
    fn usb_byte_orders_num_caps_scroll() {
        let mut leds = Leds::new();
        leds.toggle_num();
        assert_eq!(leds.usb_byte(), 0x01);
        leds.toggle_caps();
        assert_eq!(leds.usb_byte(), 0x03);
        leds.toggle_scroll();
        assert_eq!(leds.usb_byte(), 0x07);
        assert_eq!(leds.ps2_byte(), 0x07);
    }

    #[test]
    fn encodings_differ_for_single_lock() {
        let mut leds = Leds::new();
        leds.toggle_num();
        assert_eq!(leds.ps2_byte(), 0x02);
        assert_eq!(leds.usb_byte(), 0x01);
        leds.toggle_num();
        leds.toggle_caps();
        assert_eq!(leds.ps2_byte(), 0x04);
        assert_eq!(leds.usb_byte(), 0x02);
    }

    #[test]
    fn toggles_return_the_new_state() {
        let mut leds = Leds::new();
        assert!(leds.toggle_caps());
        assert!(!leds.toggle_caps());
        assert!(!leds.caps());
        assert!(leds.toggle_num());
        assert!(leds.toggle_scroll());
        assert_eq!(leds.ps2_byte(), 0x03);
    }
}
