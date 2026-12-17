use crate::style::Style;

pub const RECORD_HEADER: usize = 8;

pub struct Writer<'a> {
    out: &'a mut [u8],
    pos: usize,
}

impl<'a> Writer<'a> {
    pub fn new(out: &'a mut [u8]) -> Self {
        Self { out, pos: 0 }
    }

    pub fn push(&mut self, style: Style, text: &str) -> bool {
        let bytes = text.as_bytes();
        let Ok(len) = u32::try_from(bytes.len()) else {
            return false;
        };
        let Some(end) = self.pos.checked_add(RECORD_HEADER + bytes.len()) else {
            return false;
        };
        if end > self.out.len() {
            return false;
        }
        let start = self.pos;
        self.out[start] = style as u8;
        self.out[start + 1..start + 4].fill(0);
        self.out[start + 4..start + 8].copy_from_slice(&len.to_le_bytes());
        self.out[start + RECORD_HEADER..end].copy_from_slice(bytes);
        self.pos = end;
        true
    }

    pub fn len(&self) -> usize {
        self.pos
    }

    pub fn is_empty(&self) -> bool {
        self.pos == 0
    }
}

pub struct Decoder<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Decoder<'a> {
    pub const fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
}

impl<'a> Iterator for Decoder<'a> {
    type Item = (Style, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        let end = self.pos.checked_add(RECORD_HEADER)?;
        let header = self.data.get(self.pos..end)?;
        let style = Style::from_u8(header[0])?;
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let start = end;
        let end = start.checked_add(len)?;
        let text = core::str::from_utf8(self.data.get(start..end)?).ok()?;
        self.pos = end;
        Some((style, text))
    }
}

#[cfg(test)]
mod tests {
    use super::{Decoder, Writer};
    use crate::style::Style;

    #[test]
    fn records_round_trip() {
        let mut buffer = [0u8; 64];
        let mut writer = Writer::new(&mut buffer);
        assert!(writer.push(Style::Title, "Storage"));
        assert!(writer.push(Style::Dir, "  [A] Disk"));
        assert!(!writer.is_empty());
        let count = writer.len();

        let mut decoder = Decoder::new(&buffer[..count]);
        assert_eq!(decoder.next(), Some((Style::Title, "Storage")));
        assert_eq!(decoder.next(), Some((Style::Dir, "  [A] Disk")));
        assert_eq!(decoder.next(), None);
    }

    #[test]
    fn writer_rejects_an_overflow() {
        let mut buffer = [0u8; 10];
        let mut writer = Writer::new(&mut buffer);
        assert!(writer.push(Style::Text, "ab"));
        assert!(!writer.push(Style::Text, "cd"));
        assert_eq!(writer.len(), super::RECORD_HEADER + 2);
    }

    #[test]
    fn decoder_stops_on_a_truncated_record() {
        let mut buffer = [0u8; 32];
        let mut writer = Writer::new(&mut buffer);
        assert!(writer.push(Style::Success, "done"));
        let count = writer.len();
        let mut decoder = Decoder::new(&buffer[..count - 2]);
        assert_eq!(decoder.next(), None);
    }
}
