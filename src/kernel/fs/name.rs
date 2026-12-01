fn to_lower(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let cp = c as u32;
    match cp {
        0x0400..=0x040F => char::from_u32(cp + 0x50).unwrap_or(c),
        0x0410..=0x042F => char::from_u32(cp + 0x20).unwrap_or(c),
        0x0490 => 'ґ',
        _ => c,
    }
}

pub fn eq_ignore_case(a: &str, b: &str) -> bool {
    let mut b_chars = b.chars();
    for ca in a.chars() {
        match b_chars.next() {
            Some(cb) => {
                if to_lower(ca) != to_lower(cb) {
                    return false;
                }
            }
            None => return false,
        }
    }
    b_chars.next().is_none()
}

pub fn name_matches(entry_name: &str, query: &str) -> bool {
    eq_ignore_case(entry_name, query)
}
