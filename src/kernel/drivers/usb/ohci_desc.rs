pub const ED_FUNCTION_MASK: u32 = 0x0000_007f;
pub const ED_ENDPOINT_SHIFT: u32 = 7;
pub const ED_DIRECTION_SHIFT: u32 = 11;
pub const ED_LOW_SPEED: u32 = 1 << 13;
pub const ED_MAX_PACKET_SHIFT: u32 = 16;
pub const ED_HALTED: u32 = 1 << 0;
pub const ED_TOGGLE: u32 = 1 << 1;

pub const TD_CC_MASK: u32 = 0xf000_0000;
pub const TD_CC_NOT_ACCESSED: u32 = 0xf000_0000;
pub const TD_ROUND: u32 = 1 << 18;
pub const TD_DP_SETUP: u32 = 0x0000_0000;
pub const TD_DP_OUT: u32 = 0x0008_0000;
pub const TD_DP_IN: u32 = 0x0010_0000;
pub const TD_TOGGLE_DATA0: u32 = 0x0200_0000;
pub const TD_TOGGLE_DATA1: u32 = 0x0300_0000;
pub const TD_TOGGLE_ENDPOINT: u32 = 0x0000_0000;

pub const CC_NO_ERROR: u8 = 0x00;
pub const CC_STALL: u8 = 0x04;
pub const CC_DEVICE_NOT_RESPONDING: u8 = 0x05;
pub const CC_DATA_OVERRUN: u8 = 0x08;
pub const CC_DATA_UNDERRUN: u8 = 0x09;
pub const CC_BUFFER_OVERRUN: u8 = 0x0c;
pub const CC_BUFFER_UNDERRUN: u8 = 0x0d;
pub const CC_NOT_ACCESSED: u8 = 0x0f;

pub const PERIODIC_SLOTS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Out,
    In,
}

impl Direction {
    pub fn flip(self) -> Self {
        match self {
            Direction::Out => Direction::In,
            Direction::In => Direction::Out,
        }
    }

    fn info_bit(self) -> u32 {
        match self {
            Direction::Out => 1 << ED_DIRECTION_SHIFT,
            Direction::In => 2 << ED_DIRECTION_SHIFT,
        }
    }

    fn pid(self) -> u32 {
        match self {
            Direction::Out => TD_DP_OUT,
            Direction::In => TD_DP_IN,
        }
    }
}

pub fn endpoint_info(
    address: u8,
    endpoint: u8,
    direction: Option<Direction>,
    low_speed: bool,
    max_packet: u16,
) -> u32 {
    let mut info = (address as u32 & ED_FUNCTION_MASK)
        | ((endpoint as u32 & 0x0f) << ED_ENDPOINT_SHIFT)
        | ((max_packet as u32 & 0x07ff) << ED_MAX_PACKET_SHIFT);
    if let Some(direction) = direction {
        info |= direction.info_bit();
    }
    if low_speed {
        info |= ED_LOW_SPEED;
    }
    info
}

pub fn setup_info() -> u32 {
    TD_CC_NOT_ACCESSED | TD_DP_SETUP | TD_TOGGLE_DATA0
}

pub fn data_info(direction: Direction) -> u32 {
    TD_CC_NOT_ACCESSED | TD_ROUND | direction.pid() | TD_TOGGLE_DATA1
}

pub fn status_info(direction: Direction) -> u32 {
    TD_CC_NOT_ACCESSED | direction.pid() | TD_TOGGLE_DATA1
}

pub fn transfer_info(direction: Direction) -> u32 {
    TD_CC_NOT_ACCESSED | TD_ROUND | direction.pid() | TD_TOGGLE_ENDPOINT
}

pub fn condition_code(info: u32) -> u8 {
    ((info & TD_CC_MASK) >> 28) as u8
}

pub fn is_success(code: u8) -> bool {
    matches!(code, CC_NO_ERROR | CC_DATA_UNDERRUN)
}

pub fn transferred(length: usize, current_buffer: u32, buffer: usize) -> usize {
    if current_buffer == 0 {
        return length;
    }
    (current_buffer as usize)
        .saturating_sub(buffer)
        .min(length)
}

pub fn periodic_interval(raw: u8) -> usize {
    let raw = (raw as usize).clamp(1, PERIODIC_SLOTS);
    let mut interval = 1;
    while interval * 2 <= raw {
        interval *= 2;
    }
    interval
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_info_packs_address_endpoint_and_packet() {
        let info = endpoint_info(0x2a, 0x83, Some(Direction::In), false, 64);
        assert_eq!(info & ED_FUNCTION_MASK, 0x2a);
        assert_eq!((info >> ED_ENDPOINT_SHIFT) & 0x0f, 0x3);
        assert_eq!((info >> ED_DIRECTION_SHIFT) & 0x03, 0x02);
        assert_eq!((info >> ED_MAX_PACKET_SHIFT) & 0x07ff, 64);
        assert_eq!(info & ED_LOW_SPEED, 0);
    }

    #[test]
    fn endpoint_info_leaves_direction_to_the_td_for_control() {
        let info = endpoint_info(7, 0, None, true, 8);
        assert_eq!((info >> ED_DIRECTION_SHIFT) & 0x03, 0x00);
        assert_ne!(info & ED_LOW_SPEED, 0);
    }

    #[test]
    fn control_phases_use_setup_data0_and_status_data1() {
        assert_eq!(condition_code(setup_info()), CC_NOT_ACCESSED);
        assert_eq!(setup_info() & TD_DP_IN, 0);
        assert_eq!(setup_info() & TD_DP_OUT, 0);
        assert_eq!(setup_info() & 0x0300_0000, TD_TOGGLE_DATA0);

        let data = data_info(Direction::In);
        assert_eq!(data & TD_DP_IN, TD_DP_IN);
        assert_ne!(data & TD_ROUND, 0);
        assert_eq!(data & 0x0300_0000, TD_TOGGLE_DATA1);

        let status = status_info(Direction::In);
        assert_eq!(status & TD_DP_IN, TD_DP_IN);
        assert_eq!(status & TD_DP_OUT, 0);
        assert_eq!(status & 0x0300_0000, TD_TOGGLE_DATA1);
    }

    #[test]
    fn transfer_info_rounds_short_packets_and_defers_toggle() {
        let info = transfer_info(Direction::In);
        assert_eq!(info & 0x0300_0000, TD_TOGGLE_ENDPOINT);
        assert_eq!(info & TD_DP_IN, TD_DP_IN);
        assert_ne!(info & TD_ROUND, 0);
        assert_eq!(condition_code(info), CC_NOT_ACCESSED);
    }

    #[test]
    fn transferred_reads_fully_and_partially_filled_buffers() {
        assert_eq!(transferred(8, 0, 0x1000), 8);
        assert_eq!(transferred(8, 0x1003, 0x1000), 3);
        assert_eq!(transferred(8, 0x0fff, 0x1000), 0);
        assert_eq!(transferred(8, 0x2000, 0x1000), 8);
    }

    #[test]
    fn periodic_interval_is_a_power_of_two_within_the_frame_table() {
        assert_eq!(periodic_interval(0), 1);
        assert_eq!(periodic_interval(1), 1);
        assert_eq!(periodic_interval(2), 2);
        assert_eq!(periodic_interval(3), 2);
        assert_eq!(periodic_interval(10), 8);
        assert_eq!(periodic_interval(16), 16);
        assert_eq!(periodic_interval(31), 16);
        assert_eq!(periodic_interval(32), 32);
        assert_eq!(periodic_interval(200), 32);
    }

    #[test]
    fn only_no_error_and_data_underrun_count_as_success() {
        assert!(is_success(CC_NO_ERROR));
        assert!(is_success(CC_DATA_UNDERRUN));
        assert!(!is_success(CC_STALL));
        assert!(!is_success(CC_DEVICE_NOT_RESPONDING));
        assert!(!is_success(CC_NOT_ACCESSED));
    }
}
