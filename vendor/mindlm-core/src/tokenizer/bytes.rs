pub fn byte_chars() -> [u32; 256] {
    let mut chars = [0u32; 256];
    let mut assigned = [false; 256];

    for byte in 0..256usize {
        let printable = (0x21..=0x7E).contains(&byte)
            || (0xA1..=0xAC).contains(&byte)
            || (0xAE..=0xFF).contains(&byte);
        if printable {
            chars[byte] = byte as u32;
            assigned[byte] = true;
        }
    }

    let mut next = 0u32;
    for byte in 0..256usize {
        if !assigned[byte] {
            chars[byte] = 256 + next;
            next += 1;
        }
    }

    chars
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_printable_bytes_to_themselves() {
        let chars = byte_chars();
        assert_eq!(chars[b'!' as usize], '!' as u32);
        assert_eq!(chars[b'~' as usize], '~' as u32);
        assert_eq!(chars[b'a' as usize], 'a' as u32);
    }

    #[test]
    fn maps_control_bytes_into_gpt2_range() {
        let chars = byte_chars();
        assert_eq!(chars[b' ' as usize], 0x0120);
        assert_eq!(chars[b'\n' as usize], 0x010A);
        assert_eq!(chars[b'\t' as usize], 0x0109);
        assert_eq!(chars[b'\r' as usize], 0x010D);
        assert_eq!(chars[0x00], 0x0100);
    }

    #[test]
    fn assigns_unique_codes() {
        let chars = byte_chars();
        let mut seen = [false; 512];
        for code in chars {
            assert!(code < 512);
            assert!(!seen[code as usize]);
            seen[code as usize] = true;
        }
    }
}
