#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Style {
    Text = 0,
    Dir = 1,
    Error = 2,
    Success = 3,
    Title = 4,
    Hint = 5,
    Accent = 6,
    Muted = 7,
    Command = 8,
    White = 9,
}

impl Style {
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Text),
            1 => Some(Self::Dir),
            2 => Some(Self::Error),
            3 => Some(Self::Success),
            4 => Some(Self::Title),
            5 => Some(Self::Hint),
            6 => Some(Self::Accent),
            7 => Some(Self::Muted),
            8 => Some(Self::Command),
            9 => Some(Self::White),
            _ => None,
        }
    }
}
