use core::sync::atomic::{AtomicU8, Ordering};
use embedded_graphics::pixelcolor::Rgb888;
use mindos_common::palette;
use mindos_common::style::Style;
use mindos_common::theme::ThemeKind;

#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Rgb888,
    pub mauve: Rgb888,
    pub subtext: Rgb888,
    pub green: Rgb888,
    pub teal: Rgb888,
    pub text: Rgb888,
    pub red: Rgb888,
    pub overlay: Rgb888,
    pub lavender: Rgb888,
    pub surface2: Rgb888,
    pub white: Rgb888,
    pub selection: Rgb888,
    pub label: Rgb888,
    pub border: Rgb888,
    pub surface: Rgb888,
    pub accent_dim: Rgb888,
    pub gradient: bool,
    pub hud_frame: bool,
}

const fn rgb(value: palette::Rgb) -> Rgb888 {
    Rgb888::new(value.r, value.g, value.b)
}

const HUD: Palette = Palette {
    background: rgb(palette::BACKGROUND),
    mauve: rgb(palette::TITLE),
    subtext: rgb(palette::MUTED),
    green: rgb(palette::SUCCESS),
    teal: rgb(palette::ACCENT),
    text: rgb(palette::TEXT),
    red: rgb(palette::ERROR),
    overlay: rgb(palette::MUTED),
    lavender: rgb(palette::TITLE),
    surface2: rgb(palette::BORDER),
    white: rgb(palette::WHITE),
    selection: rgb(palette::SELECTION),
    label: rgb(palette::FAINT),
    border: rgb(palette::BORDER),
    surface: rgb(palette::SURFACE),
    accent_dim: rgb(palette::ACCENT_DIM),
    gradient: true,
    hud_frame: true,
};

const CLASSIC: Palette = Palette {
    background: Rgb888::new(17, 17, 27),
    mauve: Rgb888::new(203, 166, 247),
    subtext: Rgb888::new(186, 194, 222),
    green: Rgb888::new(166, 227, 161),
    teal: Rgb888::new(137, 220, 235),
    text: Rgb888::new(205, 214, 244),
    red: Rgb888::new(243, 139, 168),
    overlay: Rgb888::new(147, 154, 183),
    lavender: Rgb888::new(180, 190, 254),
    surface2: Rgb888::new(88, 91, 112),
    white: Rgb888::new(255, 255, 255),
    selection: Rgb888::new(69, 71, 90),
    label: Rgb888::new(108, 112, 134),
    border: Rgb888::new(49, 50, 68),
    surface: Rgb888::new(24, 24, 37),
    accent_dim: Rgb888::new(88, 91, 112),
    gradient: false,
    hud_frame: false,
};

static ACTIVE: AtomicU8 = AtomicU8::new(0);

pub fn active_kind() -> ThemeKind {
    if ACTIVE.load(Ordering::Acquire) == ThemeKind::Classic.id() as u8 {
        ThemeKind::Classic
    } else {
        ThemeKind::Hud
    }
}

pub fn set_kind(kind: ThemeKind) -> bool {
    let previous = ACTIVE.swap(kind.id() as u8, Ordering::AcqRel);
    previous != kind.id() as u8
}

pub fn active() -> &'static Palette {
    match active_kind() {
        ThemeKind::Hud => &HUD,
        ThemeKind::Classic => &CLASSIC,
    }
}

pub fn mauve() -> Rgb888 {
    active().mauve
}

pub fn subtext() -> Rgb888 {
    active().subtext
}

pub fn green() -> Rgb888 {
    active().green
}

pub fn teal() -> Rgb888 {
    active().teal
}

pub fn text() -> Rgb888 {
    active().text
}

pub fn red() -> Rgb888 {
    active().red
}

pub fn overlay() -> Rgb888 {
    active().overlay
}

pub fn lavender() -> Rgb888 {
    active().lavender
}

pub fn surface2() -> Rgb888 {
    active().surface2
}

pub fn white() -> Rgb888 {
    active().white
}

pub fn selection() -> Rgb888 {
    active().selection
}

pub fn label() -> Rgb888 {
    active().label
}

pub fn border() -> Rgb888 {
    active().border
}

pub fn surface() -> Rgb888 {
    active().surface
}

pub fn accent_dim() -> Rgb888 {
    active().accent_dim
}

pub fn style_color(style: Style) -> Rgb888 {
    let palette = active();
    match style {
        Style::Text => palette.text,
        Style::Dir => palette.teal,
        Style::Error => palette.red,
        Style::Success => palette.green,
        Style::Title => palette.mauve,
        Style::Hint => palette.overlay,
        Style::Accent => palette.lavender,
        Style::Muted => palette.subtext,
        Style::Command => palette.teal,
        Style::White => palette.white,
    }
}
