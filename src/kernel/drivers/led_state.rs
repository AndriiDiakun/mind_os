use crate::kernel::drivers::leds::Leds;
use crate::kernel::utils::sync::SpinMutex;

static LEDS: SpinMutex<Leds> = SpinMutex::new(Leds::new());

pub fn caps() -> bool {
    LEDS.lock().caps()
}

pub fn num() -> bool {
    LEDS.lock().num()
}

pub fn toggle_caps() {
    LEDS.lock().toggle_caps();
}

pub fn toggle_num() {
    LEDS.lock().toggle_num();
}

pub fn toggle_scroll() {
    LEDS.lock().toggle_scroll();
}

pub fn ps2_byte() -> u8 {
    LEDS.lock().ps2_byte()
}

pub fn usb_byte() -> u8 {
    LEDS.lock().usb_byte()
}
