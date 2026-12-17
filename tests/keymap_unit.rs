#[path = "../src/kernel/drivers/keymap.rs"]
mod keymap;

use keymap::{char_for, hid_physical, ps2_physical, KeyboardLayout, PhysicalKey};

#[test]
fn ps2_and_hid_agree_on_letters() {
    assert_eq!(ps2_physical(0x10), Some(PhysicalKey::KeyQ));
    assert_eq!(hid_physical(0x14), Some(PhysicalKey::KeyQ));
    assert_eq!(ps2_physical(0x1E), Some(PhysicalKey::KeyA));
    assert_eq!(hid_physical(0x04), Some(PhysicalKey::KeyA));
    assert_eq!(ps2_physical(0x32), Some(PhysicalKey::KeyM));
    assert_eq!(hid_physical(0x10), Some(PhysicalKey::KeyM));
    assert_eq!(hid_physical(0x64), Some(PhysicalKey::Backslash));
    assert_eq!(ps2_physical(0x56), Some(PhysicalKey::Backslash));
}

#[test]
fn ps2_and_hid_agree_on_digits_and_punctuation() {
    for (code, usage, key) in [
        (0x02u8, 0x1Eu8, PhysicalKey::Digit1),
        (0x0B, 0x27, PhysicalKey::Digit0),
        (0x0C, 0x2D, PhysicalKey::Minus),
        (0x1A, 0x2F, PhysicalKey::BracketLeft),
        (0x28, 0x34, PhysicalKey::Quote),
        (0x29, 0x35, PhysicalKey::Grave),
        (0x2B, 0x31, PhysicalKey::Backslash),
        (0x33, 0x36, PhysicalKey::Comma),
        (0x35, 0x38, PhysicalKey::Slash),
        (0x39, 0x2C, PhysicalKey::Space),
    ] {
        assert_eq!(ps2_physical(code), Some(key), "ps2 {code:#04x}");
        assert_eq!(hid_physical(usage), Some(key), "hid {usage:#04x}");
    }
}

#[test]
fn english_letters_respect_shift_and_caps() {
    let en = KeyboardLayout::En;
    assert_eq!(char_for(en, PhysicalKey::KeyQ, false, false), 'q');
    assert_eq!(char_for(en, PhysicalKey::KeyQ, true, false), 'Q');
    assert_eq!(char_for(en, PhysicalKey::KeyQ, false, true), 'Q');
    assert_eq!(char_for(en, PhysicalKey::KeyQ, true, true), 'q');
}

#[test]
fn english_punctuation_ignores_caps() {
    let en = KeyboardLayout::En;
    assert_eq!(char_for(en, PhysicalKey::Semicolon, false, true), ';');
    assert_eq!(char_for(en, PhysicalKey::Semicolon, true, false), ':');
    assert_eq!(char_for(en, PhysicalKey::Digit1, true, true), '!');
}

#[test]
fn ukrainian_letters_follow_physical_rows() {
    let uk = KeyboardLayout::Uk;
    assert_eq!(char_for(uk, PhysicalKey::KeyQ, false, false), 'й');
    assert_eq!(char_for(uk, PhysicalKey::KeyW, false, false), 'ц');
    assert_eq!(char_for(uk, PhysicalKey::KeyA, false, false), 'ф');
    assert_eq!(char_for(uk, PhysicalKey::Semicolon, false, false), 'ж');
    assert_eq!(char_for(uk, PhysicalKey::Quote, false, false), 'є');
    assert_eq!(char_for(uk, PhysicalKey::Backslash, false, false), '\\');
    assert_eq!(char_for(uk, PhysicalKey::Backslash, true, false), '|');
    assert_eq!(char_for(uk, PhysicalKey::Grave, true, false), 'ґ');
    assert_eq!(char_for(uk, PhysicalKey::Slash, false, false), '.');
    assert_eq!(char_for(uk, PhysicalKey::Slash, true, false), ',');
}

#[test]
fn ukrainian_uppercase_uses_shift_or_caps() {
    let uk = KeyboardLayout::Uk;
    assert_eq!(char_for(uk, PhysicalKey::KeyQ, true, false), 'Й');
    assert_eq!(char_for(uk, PhysicalKey::KeyQ, false, true), 'Й');
    assert_eq!(char_for(uk, PhysicalKey::KeyQ, true, true), 'й');
    assert_eq!(char_for(uk, PhysicalKey::BracketRight, true, false), 'Ї');
}

#[test]
fn ukrainian_digits_stay_ascii() {
    let uk = KeyboardLayout::Uk;
    assert_eq!(char_for(uk, PhysicalKey::Digit4, false, false), '4');
    assert_eq!(char_for(uk, PhysicalKey::Digit4, true, false), '$');
    assert_eq!(char_for(uk, PhysicalKey::Space, false, false), ' ');
}

#[test]
fn layout_cycle_toggles_between_two_layouts() {
    keymap::set_layout(KeyboardLayout::En);
    assert_eq!(keymap::layout(), KeyboardLayout::En);
    assert_eq!(keymap::cycle_layout(), KeyboardLayout::Uk);
    assert_eq!(keymap::layout(), KeyboardLayout::Uk);
    assert_eq!(keymap::cycle_layout(), KeyboardLayout::En);
}

#[test]
fn unknown_scancodes_have_no_physical_key() {
    assert_eq!(ps2_physical(0x00), None);
    assert_eq!(ps2_physical(0x7F), None);
    assert_eq!(hid_physical(0x00), None);
    assert_eq!(hid_physical(0x70), None);
}
