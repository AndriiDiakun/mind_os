use alloc::string::String;
use alloc::vec::Vec;

use super::Tokenizer;

pub struct StreamDecoder<'a> {
    tokenizer: &'a Tokenizer,
    pending: Vec<u8>,
}

impl<'a> StreamDecoder<'a> {
    pub fn new(tokenizer: &'a Tokenizer) -> Self {
        Self {
            tokenizer,
            pending: Vec::new(),
        }
    }

    pub fn push(&mut self, id: u32) -> String {
        self.tokenizer.token_bytes(id, &mut self.pending);
        drain_bytes(&mut self.pending)
    }

    pub fn finish(&mut self) -> String {
        take_lossy(&mut self.pending)
    }
}

fn drain_bytes(pending: &mut Vec<u8>) -> String {
    let mut out = String::new();
    loop {
        match core::str::from_utf8(pending) {
            Ok(text) => {
                out.push_str(text);
                pending.clear();
                break;
            }
            Err(error) => {
                let valid = error.valid_up_to();
                if valid > 0 {
                    if let Ok(text) = core::str::from_utf8(&pending[..valid]) {
                        out.push_str(text);
                    }
                    pending.drain(..valid);
                }
                match error.error_len() {
                    Some(length) => {
                        out.push(core::char::REPLACEMENT_CHARACTER);
                        pending.drain(..length);
                    }
                    None => break,
                }
            }
        }
    }
    out
}

fn take_lossy(pending: &mut Vec<u8>) -> String {
    let text = String::from_utf8_lossy(pending).into_owned();
    pending.clear();
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn passes_complete_text_through() {
        let mut pending = Vec::from(b"hello" as &[u8]);
        assert_eq!(drain_bytes(&mut pending), "hello");
        assert!(pending.is_empty());
    }

    #[test]
    fn waits_for_the_rest_of_a_two_byte_character() {
        let mut pending = vec![0xD0];
        assert_eq!(drain_bytes(&mut pending), "");
        assert_eq!(pending, vec![0xD0]);
        pending.push(0xBF);
        assert_eq!(drain_bytes(&mut pending), "п");
        assert!(pending.is_empty());
    }

    #[test]
    fn keeps_only_the_incomplete_tail() {
        let bytes = Vec::from("при".as_bytes());
        let last = *bytes.last().expect("byte");
        let mut pending = bytes[..bytes.len() - 1].to_vec();
        assert_eq!(drain_bytes(&mut pending), "пр");
        assert_eq!(pending.len(), 1);
        pending.push(last);
        assert_eq!(drain_bytes(&mut pending), "и");
        assert!(pending.is_empty());
    }

    #[test]
    fn waits_for_the_rest_of_a_four_byte_character() {
        let bytes = Vec::from("😀".as_bytes());
        for (index, _) in bytes.iter().enumerate().take(bytes.len() - 1) {
            let mut pending = bytes[..=index].to_vec();
            assert_eq!(drain_bytes(&mut pending), "");
            assert_eq!(pending, bytes[..=index]);
        }
        let mut pending = bytes.clone();
        assert_eq!(drain_bytes(&mut pending), "😀");
        assert!(pending.is_empty());
    }

    #[test]
    fn replaces_invalid_bytes_without_stopping() {
        let mut pending = vec![b'a', 0xFF, b'b'];
        assert_eq!(drain_bytes(&mut pending), "a\u{FFFD}b");
        assert!(pending.is_empty());
    }

    #[test]
    fn finish_flushes_an_incomplete_tail() {
        let mut pending = vec![0xD0];
        assert_eq!(take_lossy(&mut pending), "\u{FFFD}");
        assert!(pending.is_empty());
    }
}
