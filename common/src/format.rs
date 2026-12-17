struct Buffer<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl<'a> Buffer<'a> {
    fn new(bytes: &'a mut [u8]) -> Self {
        Self { bytes, len: 0 }
    }

    fn push_char(&mut self, ch: u8) {
        if self.len < self.bytes.len() {
            self.bytes[self.len] = ch;
            self.len += 1;
        }
    }

    fn push_str(&mut self, text: &str) {
        for byte in text.bytes() {
            self.push_char(byte);
        }
    }

    fn finish(self) -> &'a str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

fn format_u64_into(mut value: u64, buf: &mut [u8]) -> &str {
    if value == 0 {
        if let Some(first) = buf.first_mut() {
            *first = b'0';
            return core::str::from_utf8(&buf[..1]).unwrap_or("");
        }
        return "";
    }
    let mut temp = [0u8; 20];
    let mut index = 0;
    while value > 0 && index < temp.len() {
        temp[index] = b'0' + (value % 10) as u8;
        value /= 10;
        index += 1;
    }
    let length = index.min(buf.len());
    for offset in 0..length {
        buf[offset] = temp[index - 1 - offset];
    }
    core::str::from_utf8(&buf[..length]).unwrap_or("")
}

pub fn format_u32(value: u32, buf: &mut [u8]) -> &str {
    format_u64_into(value as u64, buf)
}

pub fn format_u32_padded(value: u32, buf: &mut [u8]) -> &str {
    let mut temp = [0u8; 20];
    let mut index = 0;
    let mut value = value;
    while (value > 0 || index < 2) && index < temp.len() {
        temp[index] = b'0' + (value % 10) as u8;
        value /= 10;
        index += 1;
    }
    let length = index.min(buf.len());
    for offset in 0..length {
        buf[offset] = temp[index - 1 - offset];
    }
    core::str::from_utf8(&buf[..length]).unwrap_or("")
}

pub fn format_size_into<'a>(bytes: u64, buf: &'a mut [u8]) -> &'a str {
    let mut out = Buffer::new(buf);
    if bytes < 1024 {
        let mut digits = [0u8; 20];
        out.push_str(format_u64_into(bytes, &mut digits));
        out.push_str(" B");
        return out.finish();
    }
    const UNITS: [(u64, &str); 4] = [
        (1024 * 1024 * 1024 * 1024, "TB"),
        (1024 * 1024 * 1024, "GB"),
        (1024 * 1024, "MB"),
        (1024, "KB"),
    ];
    for (divisor, unit) in UNITS {
        if bytes >= divisor {
            let mut whole = bytes / divisor;
            let remainder = bytes % divisor;
            let mut tenth = (remainder * 10 + divisor / 2) / divisor;
            if tenth >= 10 {
                whole += 1;
                tenth = 0;
            }
            let mut digits = [0u8; 20];
            out.push_str(format_u64_into(whole, &mut digits));
            if whole < 10 && tenth > 0 {
                out.push_char(b'.');
                out.push_char(b'0' + tenth as u8);
            }
            out.push_char(b' ');
            out.push_str(unit);
            return out.finish();
        }
    }
    let mut digits = [0u8; 20];
    out.push_str(format_u64_into(bytes, &mut digits));
    out.push_str(" B");
    out.finish()
}

pub struct UptimeUnits<'a> {
    pub days: &'a str,
    pub hours: &'a str,
    pub minutes: &'a str,
    pub seconds: &'a str,
}

pub fn format_uptime_into<'a>(
    total_secs: u64,
    units: &UptimeUnits<'_>,
    buf: &'a mut [u8],
) -> &'a str {
    let days = total_secs / 86400;
    let hours = (total_secs % 86400) / 3600;
    let minutes = (total_secs % 3600) / 60;
    let seconds = total_secs % 60;
    let mut out = Buffer::new(buf);
    let mut digits = [0u8; 20];
    if days > 0 {
        out.push_str(format_u64_into(days, &mut digits));
        out.push_str(units.days);
    }
    if days > 0 || hours > 0 {
        out.push_str(format_u64_into(hours, &mut digits));
        out.push_str(units.hours);
    }
    if days > 0 || hours > 0 || minutes > 0 {
        out.push_str(format_u64_into(minutes, &mut digits));
        out.push_str(units.minutes);
    }
    out.push_str(format_u64_into(seconds, &mut digits));
    out.push_str(units.seconds);
    out.finish()
}

#[cfg(test)]
mod tests {
    use super::{format_size_into, format_uptime_into, UptimeUnits};

    fn assert_size(bytes: u64, expected: &str) {
        let mut buffer = [0u8; 32];
        assert_eq!(format_size_into(bytes, &mut buffer), expected);
    }

    #[test]
    fn format_size_picks_human_units() {
        assert_size(0, "0 B");
        assert_size(1023, "1023 B");
        assert_size(1024, "1 KB");
        assert_size(1536, "1.5 KB");
        assert_size(64 * 1024, "64 KB");
        assert_size(1024 * 1024, "1 MB");
        assert_size(1024 * 1024 + 512 * 1024, "1.5 MB");
        assert_size(1024 * 1024 * 1024, "1 GB");
        assert_size(1024 * 1024 * 1024 * 1024, "1 TB");
    }

    #[test]
    fn format_size_rounds_to_tenths_and_whole_units() {
        assert_size(9_999, "9.8 KB");
        assert_size(10_239, "10 KB");
        assert_size(4_000_000_000, "3.7 GB");
    }

    #[test]
    fn uptime_uses_human_units() {
        let units = UptimeUnits {
            days: "d ",
            hours: "h ",
            minutes: "m ",
            seconds: "s",
        };
        let mut buffer = [0u8; 32];
        assert_eq!(format_uptime_into(5, &units, &mut buffer), "5s");
        assert_eq!(format_uptime_into(65, &units, &mut buffer), "1m 5s");
        assert_eq!(format_uptime_into(3661, &units, &mut buffer), "1h 1m 1s");
        assert_eq!(
            format_uptime_into(90061, &units, &mut buffer),
            "1d 1h 1m 1s"
        );
    }
}
