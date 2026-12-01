use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn expand(&self, margin: i32) -> Self {
        Self::new(
            self.x - margin,
            self.y - margin,
            self.w + margin * 2,
            self.h + margin * 2,
        )
    }

    pub fn union(&self, other: &Rect) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let right = (self.x + self.w).max(other.x + other.w);
        let bottom = (self.y + self.h).max(other.y + other.h);
        Self::new(x, y, right - x, bottom - y)
    }

    pub fn intersects(&self, other: &Rect) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hover {
    Home,
    Chip(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChipAction {
    Command(&'static str),
    Drives,
    Lang,
}

pub struct Chip {
    pub label: &'static str,
    pub action: ChipAction,
    pub text_w: i32,
    pub rect: Rect,
}

pub struct Layout {
    pub chips: Vec<Chip>,
    pub home: Rect,
    pub home_text_w: i32,
    pub margin: i32,
}

impl Layout {
    pub fn chip_at(&self, x: i32, y: i32) -> Option<(usize, ChipAction)> {
        self.chips
            .iter()
            .position(|chip| chip.rect.contains(x, y))
            .map(|index| (index, self.chips[index].action))
    }

    pub fn home_at(&self, x: i32, y: i32) -> bool {
        self.home.contains(x, y)
    }

    pub fn hover_at(&self, dashboard_visible: bool, x: i32, y: i32) -> Option<Hover> {
        if self.home_at(x, y) {
            return Some(Hover::Home);
        }
        if dashboard_visible {
            if let Some((index, _)) = self.chip_at(x, y) {
                return Some(Hover::Chip(index));
            }
        }
        None
    }

    pub fn chip_region(&self, index: usize) -> Option<Rect> {
        self.chips
            .get(index)
            .map(|chip| chip.rect.expand(self.margin))
    }

    pub fn band(&self) -> Option<Rect> {
        let mut chips = self.chips.iter();
        let first = chips.next()?;
        let mut band = first.rect.expand(self.margin);
        for chip in chips {
            band = band.union(&chip.rect.expand(self.margin));
        }
        Some(band)
    }
}
