#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Backspace,
    Enter,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Delete,
    Escape,
    Tab,
    Save,
    Layout,
    Copy,
    Paste,
    F11,
}

pub struct EncodedKey {
    bytes: [u8; 8],
    len: usize,
}

impl EncodedKey {
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl Key {
    pub fn encode(self) -> Option<EncodedKey> {
        let mut bytes = [0u8; 8];
        let source: &[u8] = match self {
            Self::Char(character) => {
                let mut buffer = [0u8; 4];
                let text = character.encode_utf8(&mut buffer);
                bytes[..text.len()].copy_from_slice(text.as_bytes());
                return Some(EncodedKey {
                    bytes,
                    len: text.len(),
                });
            }
            Self::Backspace => &[0x7F],
            Self::Enter => b"\n",
            Self::Up => b"\x1b[A",
            Self::Down => b"\x1b[B",
            Self::Right => b"\x1b[C",
            Self::Left => b"\x1b[D",
            Self::Home => b"\x1b[H",
            Self::End => b"\x1b[F",
            Self::PageUp => b"\x1b[5~",
            Self::PageDown => b"\x1b[6~",
            Self::Delete => b"\x1b[3~",
            Self::Escape => b"\x1b",
            Self::Tab => b"\t",
            Self::Save | Self::Layout | Self::Copy | Self::Paste | Self::F11 => return None,
        };
        let len = source.len();
        bytes[..len].copy_from_slice(source);
        Some(EncodedKey { bytes, len })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Numpad {
    Num0,
    Num1,
    Num2,
    Num3,
    Num4,
    Num5,
    Num6,
    Num7,
    Num8,
    Num9,
    Dot,
    Slash,
    Star,
    Minus,
    Plus,
    Enter,
}

pub fn numpad_key(pad: Numpad, num_lock: bool) -> Option<Key> {
    let character = match pad {
        Numpad::Num0 => '0',
        Numpad::Num1 => '1',
        Numpad::Num2 => '2',
        Numpad::Num3 => '3',
        Numpad::Num4 => '4',
        Numpad::Num5 => '5',
        Numpad::Num6 => '6',
        Numpad::Num7 => '7',
        Numpad::Num8 => '8',
        Numpad::Num9 => '9',
        Numpad::Dot => '.',
        Numpad::Slash => '/',
        Numpad::Star => '*',
        Numpad::Minus => '-',
        Numpad::Plus => '+',
        Numpad::Enter => return Some(Key::Enter),
    };
    let operator = matches!(
        pad,
        Numpad::Slash | Numpad::Star | Numpad::Minus | Numpad::Plus
    );
    if num_lock || operator {
        return Some(Key::Char(character));
    }
    match pad {
        Numpad::Num8 => Some(Key::Up),
        Numpad::Num2 => Some(Key::Down),
        Numpad::Num4 => Some(Key::Left),
        Numpad::Num6 => Some(Key::Right),
        Numpad::Num7 => Some(Key::Home),
        Numpad::Num1 => Some(Key::End),
        Numpad::Dot => Some(Key::Delete),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGITS: [(Numpad, char); 10] = [
        (Numpad::Num0, '0'),
        (Numpad::Num1, '1'),
        (Numpad::Num2, '2'),
        (Numpad::Num3, '3'),
        (Numpad::Num4, '4'),
        (Numpad::Num5, '5'),
        (Numpad::Num6, '6'),
        (Numpad::Num7, '7'),
        (Numpad::Num8, '8'),
        (Numpad::Num9, '9'),
    ];

    fn types(pad: Numpad, num_lock: bool, expected: char) -> bool {
        matches!(numpad_key(pad, num_lock), Some(Key::Char(c)) if c == expected)
    }

    #[test]
    fn num_lock_on_types_digits() {
        for (pad, digit) in DIGITS {
            assert!(types(pad, true, digit));
        }
        assert!(types(Numpad::Dot, true, '.'));
    }

    #[test]
    fn num_lock_off_turns_digits_into_navigation() {
        assert!(matches!(numpad_key(Numpad::Num8, false), Some(Key::Up)));
        assert!(matches!(numpad_key(Numpad::Num2, false), Some(Key::Down)));
        assert!(matches!(numpad_key(Numpad::Num4, false), Some(Key::Left)));
        assert!(matches!(numpad_key(Numpad::Num6, false), Some(Key::Right)));
        assert!(matches!(numpad_key(Numpad::Num7, false), Some(Key::Home)));
        assert!(matches!(numpad_key(Numpad::Num1, false), Some(Key::End)));
        assert!(matches!(numpad_key(Numpad::Dot, false), Some(Key::Delete)));
    }

    #[test]
    fn num_lock_off_hides_digits_without_navigation() {
        for pad in [
            Numpad::Num0,
            Numpad::Num3,
            Numpad::Num5,
            Numpad::Num9,
        ] {
            assert!(numpad_key(pad, false).is_none());
        }
    }

    #[test]
    fn operators_ignore_num_lock() {
        let operators = [
            (Numpad::Slash, '/'),
            (Numpad::Star, '*'),
            (Numpad::Minus, '-'),
            (Numpad::Plus, '+'),
        ];
        for (pad, character) in operators {
            assert!(types(pad, true, character));
            assert!(types(pad, false, character));
        }
    }

    #[test]
    fn numpad_enter_ignores_num_lock() {
        assert!(matches!(numpad_key(Numpad::Enter, true), Some(Key::Enter)));
        assert!(matches!(numpad_key(Numpad::Enter, false), Some(Key::Enter)));
    }

    #[test]
    fn encodes_text_and_control_keys() {
        assert_eq!(Key::Char('a').encode().unwrap().as_bytes(), b"a");
        assert_eq!(Key::Char('Я').encode().unwrap().as_bytes(), "Я".as_bytes());
        assert_eq!(Key::Enter.encode().unwrap().as_bytes(), b"\n");
        assert_eq!(Key::Backspace.encode().unwrap().as_bytes(), b"\x7f");
        assert_eq!(Key::Tab.encode().unwrap().as_bytes(), b"\t");
        assert_eq!(Key::Escape.encode().unwrap().as_bytes(), b"\x1b");
    }

    #[test]
    fn encodes_navigation_as_ansi_sequences() {
        assert_eq!(Key::Up.encode().unwrap().as_bytes(), b"\x1b[A");
        assert_eq!(Key::Down.encode().unwrap().as_bytes(), b"\x1b[B");
        assert_eq!(Key::Right.encode().unwrap().as_bytes(), b"\x1b[C");
        assert_eq!(Key::Left.encode().unwrap().as_bytes(), b"\x1b[D");
        assert_eq!(Key::Home.encode().unwrap().as_bytes(), b"\x1b[H");
        assert_eq!(Key::End.encode().unwrap().as_bytes(), b"\x1b[F");
        assert_eq!(Key::Delete.encode().unwrap().as_bytes(), b"\x1b[3~");
    }

    #[test]
    fn hides_non_text_keys() {
        for key in [Key::Save, Key::Layout, Key::Copy, Key::Paste, Key::F11] {
            assert!(key.encode().is_none());
        }
    }
}
