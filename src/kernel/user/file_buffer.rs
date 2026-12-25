pub fn read_buffered(data: &[u8], offset: &mut usize, out: &mut [u8], chunk: usize) -> usize {
    if out.is_empty() || *offset >= data.len() {
        return 0;
    }
    let available = data.len() - *offset;
    let count = available.min(out.len()).min(chunk);
    out[..count].copy_from_slice(&data[*offset..*offset + count]);
    *offset += count;
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_inside_the_buffer() {
        let data = b"hello";
        let mut offset = 1;
        let mut out = [0u8; 8];
        assert_eq!(read_buffered(data, &mut offset, &mut out, 8), 4);
        assert_eq!(&out[..4], b"ello");
        assert_eq!(offset, 5);
    }

    #[test]
    fn offset_past_end_returns_zero_without_panicking() {
        let data = b"";
        let mut offset = 1;
        let mut out = [0u8; 4];
        assert_eq!(read_buffered(data, &mut offset, &mut out, 4), 0);
        assert_eq!(offset, 1);

        let data = b"abc";
        let mut offset = 7;
        assert_eq!(read_buffered(data, &mut offset, &mut out, 4), 0);
        assert_eq!(offset, 7);
    }

    #[test]
    fn offset_at_end_and_chunk_limit_stay_bounded() {
        let data = b"abcdef";
        let mut offset = 6;
        let mut out = [0u8; 4];
        assert_eq!(read_buffered(data, &mut offset, &mut out, 4), 0);
        offset = 0;
        assert_eq!(read_buffered(data, &mut offset, &mut out, 2), 2);
        assert_eq!(offset, 2);
    }
}
