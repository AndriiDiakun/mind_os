#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

pub const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

pub const BACKGROUND: Rgb = rgb(10, 14, 22);
pub const GLOW_CYAN: Rgb = rgb(28, 112, 145);
pub const GLOW_BLUE: Rgb = rgb(24, 66, 110);
pub const SURFACE: Rgb = rgb(17, 26, 39);
pub const BORDER: Rgb = rgb(44, 83, 103);
pub const ACCENT: Rgb = rgb(103, 232, 249);
pub const ACCENT_DIM: Rgb = rgb(58, 168, 201);
pub const TEXT: Rgb = rgb(244, 247, 251);
pub const MUTED: Rgb = rgb(138, 156, 176);
pub const FAINT: Rgb = rgb(108, 112, 134);
pub const TITLE: Rgb = rgb(180, 190, 254);
pub const SUCCESS: Rgb = rgb(166, 227, 161);
pub const WARNING: Rgb = rgb(249, 226, 175);
pub const ERROR: Rgb = rgb(243, 139, 168);
pub const SELECTION: Rgb = rgb(22, 40, 58);
pub const WHITE: Rgb = rgb(255, 255, 255);
pub const BOOT_BACKGROUND: Rgb = rgb(17, 17, 27);
