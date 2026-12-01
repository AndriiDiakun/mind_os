use alloc::string::String;
use alloc::vec::Vec;

pub fn utf16_to_string(units: &[u16]) -> String {
    let mut text = String::new();
    for ch in char::decode_utf16(units.iter().copied()) {
        text.push(ch.unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    text
}

pub fn utf16le_bytes_to_string(bytes: &[u8]) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        units.push(u16::from_le_bytes([pair[0], pair[1]]));
    }
    utf16_to_string(&units)
}

pub fn string_to_utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_ascii() {
        let units = string_to_utf16("model.gguf");
        assert_eq!(utf16_to_string(&units), "model.gguf");
    }

    #[test]
    fn decodes_cyrillic() {
        let units = string_to_utf16("модель");
        let bytes: Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        assert_eq!(utf16le_bytes_to_string(&bytes), "модель");
    }

    #[test]
    fn replaces_unpaired_surrogate() {
        let text = utf16_to_string(&[0xD800]);
        assert_eq!(text, "\u{FFFD}");
    }
}
