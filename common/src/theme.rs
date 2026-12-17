#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemeKind {
    Hud,
    Classic,
}

impl ThemeKind {
    pub fn parse(value: &str) -> Option<Self> {
        let text = value.trim();
        if text.eq_ignore_ascii_case("hud") {
            Some(Self::Hud)
        } else if text.eq_ignore_ascii_case("classic") {
            Some(Self::Classic)
        } else {
            None
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Hud => "hud",
            Self::Classic => "classic",
        }
    }

    pub fn id(self) -> u64 {
        match self {
            Self::Hud => 0,
            Self::Classic => 1,
        }
    }

    pub fn from_id(value: u64) -> Option<Self> {
        match value {
            0 => Some(Self::Hud),
            1 => Some(Self::Classic),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ThemeKind;

    #[test]
    fn parses_theme_names() {
        assert_eq!(ThemeKind::parse("hud"), Some(ThemeKind::Hud));
        assert_eq!(ThemeKind::parse(" Classic "), Some(ThemeKind::Classic));
        assert_eq!(ThemeKind::parse("other"), None);
    }

    #[test]
    fn maps_theme_ids() {
        assert_eq!(ThemeKind::from_id(ThemeKind::Hud.id()), Some(ThemeKind::Hud));
        assert_eq!(
            ThemeKind::from_id(ThemeKind::Classic.id()),
            Some(ThemeKind::Classic)
        );
        assert_eq!(ThemeKind::from_id(9), None);
    }
}
