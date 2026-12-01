pub fn blend_u8(dst: u8, src: u8, alpha: u8) -> u8 {
    let inverse = 255 - alpha as u32;
    ((src as u32 * alpha as u32 + dst as u32 * inverse + 127) / 255) as u8
}

pub fn add_u8(dst: u8, src: u8, alpha: u8) -> u8 {
    let add = (src as u32 * alpha as u32 + 127) / 255;
    (dst as u32 + add).min(255) as u8
}

pub fn unpack_channel(word: u32, shift: u8, bits: u8) -> u8 {
    if bits == 0 || bits > 32 {
        return 0;
    }
    let mask = if bits >= 32 {
        u32::MAX
    } else {
        (1u32 << bits) - 1
    };
    let value = (word >> shift) & mask;
    ((value as u64 * 255 + (mask as u64) / 2) / mask as u64) as u8
}

pub fn arc_alpha(index: i32, span: i32) -> u8 {
    if span <= 0 || index < 0 || index >= span {
        return 0;
    }
    let level = index * 255 / span;
    let inverse = 255 - level;
    (inverse * inverse / 255) as u8
}

pub fn glow_alpha(distance: i32, extent: i32) -> u8 {
    if extent <= 0 || distance < 0 || distance >= extent {
        return 0;
    }
    let level = 255 - distance * 255 / extent;
    (level * level / 255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_hits_both_endpoints() {
        assert_eq!(blend_u8(10, 200, 0), 10);
        assert_eq!(blend_u8(10, 200, 255), 200);
        let middle = blend_u8(0, 200, 128);
        assert!((99..=101).contains(&middle), "middle was {middle}");
    }

    #[test]
    fn add_saturates() {
        assert_eq!(add_u8(250, 200, 255), 255);
        assert_eq!(add_u8(10, 200, 0), 10);
        assert_eq!(add_u8(0, 255, 128), 128);
    }

    #[test]
    fn channel_unpack_scales_to_full_range() {
        assert_eq!(unpack_channel(0xAB, 0, 8), 0xAB);
        assert_eq!(unpack_channel(0x1F, 0, 5), 255);
        assert_eq!(unpack_channel(0x00, 0, 5), 0);
        let mid = unpack_channel(0x20, 0, 6);
        assert!((128..=130).contains(&mid), "mid was {mid}");
        assert_eq!(unpack_channel(0xFFFF_FFFF, 0, 32), 255);
        assert_eq!(unpack_channel(0xFFFF_FFFF, 0, 0), 0);
    }

    #[test]
    fn arc_fades_from_head_to_tail() {
        let span = 600;
        assert_eq!(arc_alpha(0, span), 255);
        assert_eq!(arc_alpha(span, span), 0);
        assert_eq!(arc_alpha(span - 1, span), 0);
        let mut previous = 255;
        for index in (0..span).step_by(25) {
            let current = arc_alpha(index, span);
            assert!(current <= previous);
            previous = current;
        }
    }

    #[test]
    fn glow_falls_off_with_distance() {
        assert_eq!(glow_alpha(0, 20), 255);
        assert_eq!(glow_alpha(20, 20), 0);
        assert!(glow_alpha(4, 20) > glow_alpha(12, 20));
        assert_eq!(glow_alpha(-1, 20), 0);
        assert_eq!(glow_alpha(3, 0), 0);
    }
}
