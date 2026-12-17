use core::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum KeyboardLayout {
    En = 0,
    Uk = 1,
}

impl KeyboardLayout {
    pub fn label(self) -> &'static str {
        match self {
            KeyboardLayout::En => "EN",
            KeyboardLayout::Uk => "UK",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum PhysicalKey {
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    Digit0,
    Minus,
    Equal,
    KeyQ,
    KeyW,
    KeyE,
    KeyR,
    KeyT,
    KeyY,
    KeyU,
    KeyI,
    KeyO,
    KeyP,
    BracketLeft,
    BracketRight,
    KeyA,
    KeyS,
    KeyD,
    KeyF,
    KeyG,
    KeyH,
    KeyJ,
    KeyK,
    KeyL,
    Semicolon,
    Quote,
    Grave,
    Backslash,
    KeyZ,
    KeyX,
    KeyC,
    KeyV,
    KeyB,
    KeyN,
    KeyM,
    Comma,
    Period,
    Slash,
    Space,
}

pub const PHYSICAL_KEYS: usize = 48;

#[derive(Clone, Copy)]
struct KeyChars {
    lower: char,
    upper: char,
    letter: bool,
}

const fn key(lower: char, upper: char, letter: bool) -> KeyChars {
    KeyChars {
        lower,
        upper,
        letter,
    }
}

const fn plain(lower: char, upper: char) -> KeyChars {
    key(lower, upper, false)
}

const fn letter(lower: char, upper: char) -> KeyChars {
    key(lower, upper, true)
}

const EN: [KeyChars; PHYSICAL_KEYS] = [
    plain('1', '!'),
    plain('2', '@'),
    plain('3', '#'),
    plain('4', '$'),
    plain('5', '%'),
    plain('6', '^'),
    plain('7', '&'),
    plain('8', '*'),
    plain('9', '('),
    plain('0', ')'),
    plain('-', '_'),
    plain('=', '+'),
    letter('q', 'Q'),
    letter('w', 'W'),
    letter('e', 'E'),
    letter('r', 'R'),
    letter('t', 'T'),
    letter('y', 'Y'),
    letter('u', 'U'),
    letter('i', 'I'),
    letter('o', 'O'),
    letter('p', 'P'),
    plain('[', '{'),
    plain(']', '}'),
    letter('a', 'A'),
    letter('s', 'S'),
    letter('d', 'D'),
    letter('f', 'F'),
    letter('g', 'G'),
    letter('h', 'H'),
    letter('j', 'J'),
    letter('k', 'K'),
    letter('l', 'L'),
    plain(';', ':'),
    plain('\'', '"'),
    plain('`', '~'),
    plain('\\', '|'),
    letter('z', 'Z'),
    letter('x', 'X'),
    letter('c', 'C'),
    letter('v', 'V'),
    letter('b', 'B'),
    letter('n', 'N'),
    letter('m', 'M'),
    plain(',', '<'),
    plain('.', '>'),
    plain('/', '?'),
    plain(' ', ' '),
];

const UK: [KeyChars; PHYSICAL_KEYS] = [
    plain('1', '!'),
    plain('2', '@'),
    plain('3', '#'),
    plain('4', '$'),
    plain('5', '%'),
    plain('6', '^'),
    plain('7', '&'),
    plain('8', '*'),
    plain('9', '('),
    plain('0', ')'),
    plain('-', '_'),
    plain('=', '+'),
    letter('й', 'Й'),
    letter('ц', 'Ц'),
    letter('у', 'У'),
    letter('к', 'К'),
    letter('е', 'Е'),
    letter('н', 'Н'),
    letter('г', 'Г'),
    letter('ш', 'Ш'),
    letter('щ', 'Щ'),
    letter('з', 'З'),
    letter('х', 'Х'),
    letter('ї', 'Ї'),
    letter('ф', 'Ф'),
    letter('і', 'І'),
    letter('в', 'В'),
    letter('а', 'А'),
    letter('п', 'П'),
    letter('р', 'Р'),
    letter('о', 'О'),
    letter('л', 'Л'),
    letter('д', 'Д'),
    letter('ж', 'Ж'),
    letter('є', 'Є'),
    plain('\'', 'ґ'),
    plain('\\', '|'),
    letter('я', 'Я'),
    letter('ч', 'Ч'),
    letter('с', 'С'),
    letter('м', 'М'),
    letter('и', 'И'),
    letter('т', 'Т'),
    letter('ь', 'Ь'),
    letter('б', 'Б'),
    letter('ю', 'Ю'),
    plain('.', ','),
    plain(' ', ' '),
];

fn table(layout: KeyboardLayout) -> &'static [KeyChars; PHYSICAL_KEYS] {
    match layout {
        KeyboardLayout::En => &EN,
        KeyboardLayout::Uk => &UK,
    }
}

pub fn char_for(layout: KeyboardLayout, key: PhysicalKey, shift: bool, caps: bool) -> char {
    let chars = &table(layout)[key as usize];
    let upper = if chars.letter { shift ^ caps } else { shift };
    if upper {
        chars.upper
    } else {
        chars.lower
    }
}

pub fn ps2_physical(code: u8) -> Option<PhysicalKey> {
    Some(match code {
        0x02 => PhysicalKey::Digit1,
        0x03 => PhysicalKey::Digit2,
        0x04 => PhysicalKey::Digit3,
        0x05 => PhysicalKey::Digit4,
        0x06 => PhysicalKey::Digit5,
        0x07 => PhysicalKey::Digit6,
        0x08 => PhysicalKey::Digit7,
        0x09 => PhysicalKey::Digit8,
        0x0A => PhysicalKey::Digit9,
        0x0B => PhysicalKey::Digit0,
        0x0C => PhysicalKey::Minus,
        0x0D => PhysicalKey::Equal,
        0x10 => PhysicalKey::KeyQ,
        0x11 => PhysicalKey::KeyW,
        0x12 => PhysicalKey::KeyE,
        0x13 => PhysicalKey::KeyR,
        0x14 => PhysicalKey::KeyT,
        0x15 => PhysicalKey::KeyY,
        0x16 => PhysicalKey::KeyU,
        0x17 => PhysicalKey::KeyI,
        0x18 => PhysicalKey::KeyO,
        0x19 => PhysicalKey::KeyP,
        0x1A => PhysicalKey::BracketLeft,
        0x1B => PhysicalKey::BracketRight,
        0x1E => PhysicalKey::KeyA,
        0x1F => PhysicalKey::KeyS,
        0x20 => PhysicalKey::KeyD,
        0x21 => PhysicalKey::KeyF,
        0x22 => PhysicalKey::KeyG,
        0x23 => PhysicalKey::KeyH,
        0x24 => PhysicalKey::KeyJ,
        0x25 => PhysicalKey::KeyK,
        0x26 => PhysicalKey::KeyL,
        0x27 => PhysicalKey::Semicolon,
        0x28 => PhysicalKey::Quote,
        0x29 => PhysicalKey::Grave,
        0x2B => PhysicalKey::Backslash,
        0x2C => PhysicalKey::KeyZ,
        0x2D => PhysicalKey::KeyX,
        0x2E => PhysicalKey::KeyC,
        0x2F => PhysicalKey::KeyV,
        0x30 => PhysicalKey::KeyB,
        0x31 => PhysicalKey::KeyN,
        0x32 => PhysicalKey::KeyM,
        0x33 => PhysicalKey::Comma,
        0x34 => PhysicalKey::Period,
        0x35 => PhysicalKey::Slash,
        0x39 => PhysicalKey::Space,
        0x56 => PhysicalKey::Backslash,
        _ => return None,
    })
}

pub fn hid_physical(usage: u8) -> Option<PhysicalKey> {
    Some(match usage {
        0x04..=0x1D => {
            let offset = (usage - 0x04) as usize;
            return Some(match offset {
                0 => PhysicalKey::KeyA,
                1 => PhysicalKey::KeyB,
                2 => PhysicalKey::KeyC,
                3 => PhysicalKey::KeyD,
                4 => PhysicalKey::KeyE,
                5 => PhysicalKey::KeyF,
                6 => PhysicalKey::KeyG,
                7 => PhysicalKey::KeyH,
                8 => PhysicalKey::KeyI,
                9 => PhysicalKey::KeyJ,
                10 => PhysicalKey::KeyK,
                11 => PhysicalKey::KeyL,
                12 => PhysicalKey::KeyM,
                13 => PhysicalKey::KeyN,
                14 => PhysicalKey::KeyO,
                15 => PhysicalKey::KeyP,
                16 => PhysicalKey::KeyQ,
                17 => PhysicalKey::KeyR,
                18 => PhysicalKey::KeyS,
                19 => PhysicalKey::KeyT,
                20 => PhysicalKey::KeyU,
                21 => PhysicalKey::KeyV,
                22 => PhysicalKey::KeyW,
                23 => PhysicalKey::KeyX,
                24 => PhysicalKey::KeyY,
                25 => PhysicalKey::KeyZ,
                _ => return None,
            });
        }
        0x1E => PhysicalKey::Digit1,
        0x1F => PhysicalKey::Digit2,
        0x20 => PhysicalKey::Digit3,
        0x21 => PhysicalKey::Digit4,
        0x22 => PhysicalKey::Digit5,
        0x23 => PhysicalKey::Digit6,
        0x24 => PhysicalKey::Digit7,
        0x25 => PhysicalKey::Digit8,
        0x26 => PhysicalKey::Digit9,
        0x27 => PhysicalKey::Digit0,
        0x2C => PhysicalKey::Space,
        0x2D => PhysicalKey::Minus,
        0x2E => PhysicalKey::Equal,
        0x2F => PhysicalKey::BracketLeft,
        0x30 => PhysicalKey::BracketRight,
        0x31 => PhysicalKey::Backslash,
        0x33 => PhysicalKey::Semicolon,
        0x34 => PhysicalKey::Quote,
        0x35 => PhysicalKey::Grave,
        0x36 => PhysicalKey::Comma,
        0x37 => PhysicalKey::Period,
        0x38 => PhysicalKey::Slash,
        0x32 => PhysicalKey::Backslash,
        0x64 => PhysicalKey::Backslash,
        _ => return None,
    })
}

static LAYOUT: AtomicU8 = AtomicU8::new(KeyboardLayout::En as u8);

pub fn layout() -> KeyboardLayout {
    match LAYOUT.load(Ordering::Relaxed) {
        value if value == KeyboardLayout::Uk as u8 => KeyboardLayout::Uk,
        _ => KeyboardLayout::En,
    }
}

pub fn set_layout(layout: KeyboardLayout) {
    LAYOUT.store(layout as u8, Ordering::Relaxed);
}

pub fn cycle_layout() -> KeyboardLayout {
    let next = match layout() {
        KeyboardLayout::En => KeyboardLayout::Uk,
        KeyboardLayout::Uk => KeyboardLayout::En,
    };
    set_layout(next);
    next
}
