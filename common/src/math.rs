pub const SIN_LUT: [i32; 256] = [
    0, 25, 50, 75, 100, 125, 150, 175, 200, 224, 249, 273, 297, 321, 345, 369,
    392, 415, 438, 460, 483, 505, 526, 548, 569, 590, 610, 630, 650, 669, 688, 706,
    724, 742, 759, 775, 792, 807, 822, 837, 851, 865, 878, 891, 903, 915, 926, 936,
    946, 955, 964, 972, 980, 987, 993, 999, 1004, 1009, 1013, 1016, 1019, 1021, 1023, 1024,
    1024, 1024, 1023, 1021, 1019, 1016, 1013, 1009, 1004, 999, 993, 987, 980, 972, 964, 955,
    946, 936, 926, 915, 903, 891, 878, 865, 851, 837, 822, 807, 792, 775, 759, 742,
    724, 706, 688, 669, 650, 630, 610, 590, 569, 548, 526, 505, 483, 460, 438, 415,
    392, 369, 345, 321, 297, 273, 249, 224, 200, 175, 150, 125, 100, 75, 50, 25,
    0, -25, -50, -75, -100, -125, -150, -175, -200, -224, -249, -273, -297, -321, -345, -369,
    -392, -415, -438, -460, -483, -505, -526, -548, -569, -590, -610, -630, -650, -669, -688, -706,
    -724, -742, -759, -775, -792, -807, -822, -837, -851, -865, -878, -891, -903, -915, -926, -936,
    -946, -955, -964, -972, -980, -987, -993, -999, -1004, -1009, -1013, -1016, -1019, -1021, -1023, -1024,
    -1024, -1024, -1023, -1021, -1019, -1016, -1013, -1009, -1004, -999, -993, -987, -980, -972, -964, -955,
    -946, -936, -926, -915, -903, -891, -878, -865, -851, -837, -822, -807, -792, -775, -759, -742,
    -724, -706, -688, -669, -650, -630, -610, -590, -569, -548, -526, -505, -483, -460, -438, -415,
    -392, -369, -345, -321, -297, -273, -249, -224, -200, -175, -150, -125, -100, -75, -50, -25,
];

pub fn sin_q16(angle: u16) -> i32 {
    let index = (angle >> 8) as usize & 0xFF;
    let fraction = (angle & 0xFF) as i32;
    let start = SIN_LUT[index];
    let end = SIN_LUT[(index + 1) & 0xFF];
    start + ((end - start) * fraction) / 256
}

pub fn cos_q16(angle: u16) -> i32 {
    sin_q16(angle.wrapping_add(16_384))
}

pub fn weekday(year: u32, month: u32, day: u32) -> u8 {
    const OFFSETS: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return 0;
    }
    let y = if month < 3 { year.saturating_sub(1) } else { year };
    ((y + y / 4 - y / 100 + y / 400 + OFFSETS[(month - 1) as usize] + day) % 7) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolated_sine_hits_quarter_turns() {
        assert_eq!(sin_q16(0), 0);
        assert_eq!(sin_q16(16_384), 1024);
        assert_eq!(sin_q16(32_768), 0);
        assert_eq!(sin_q16(49_152), -1024);
        assert_eq!(cos_q16(0), 1024);
        assert_eq!(cos_q16(32_768), -1024);
    }

    #[test]
    fn interpolated_sine_stays_in_range() {
        for angle in 0..=u16::MAX {
            let value = sin_q16(angle);
            assert!((-1024..=1024).contains(&value), "angle {angle} gave {value}");
        }
    }

    #[test]
    fn interpolation_is_continuous_at_wrap() {
        assert!(sin_q16(u16::MAX).abs() <= 25);
        assert!((sin_q16(16_383) - 1024).abs() <= 4);
        assert!((sin_q16(16_385) - 1024).abs() <= 4);
    }

    #[test]
    fn weekday_matches_known_dates() {
        assert_eq!(weekday(2026, 11, 27), 5);
        assert_eq!(weekday(2024, 2, 29), 4);
        assert_eq!(weekday(2000, 1, 1), 6);
        assert_eq!(weekday(2026, 1, 4), 0);
    }

    #[test]
    fn weekday_rejects_invalid_dates() {
        assert_eq!(weekday(2026, 0, 10), 0);
        assert_eq!(weekday(2026, 13, 10), 0);
        assert_eq!(weekday(2026, 5, 0), 0);
    }
}
