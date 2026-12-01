extern crate alloc;

#[path = "../src/kernel/terminal/chip_layout.rs"]
mod chip_layout;

use chip_layout::{Chip, ChipAction, Hover, Layout, Rect};

fn chip(
    label: &'static str,
    action: ChipAction,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    text_w: i32,
) -> Chip {
    Chip {
        label,
        action,
        text_w,
        rect: Rect::new(x, y, w, h),
    }
}

fn layout() -> Layout {
    Layout {
        chips: vec![
            chip("Files", ChipAction::Command("ls"), 100, 700, 80, 40, 40),
            chip("Drives", ChipAction::Drives, 190, 700, 90, 40, 50),
        ],
        home: Rect::new(560, 20, 160, 36),
        home_text_w: 128,
        margin: 3,
    }
}

#[test]
fn contains_uses_half_open_bounds() {
    let rect = Rect::new(10, 20, 30, 40);
    assert!(rect.contains(10, 20));
    assert!(rect.contains(39, 59));
    assert!(!rect.contains(40, 59));
    assert!(!rect.contains(39, 60));
    assert!(!rect.contains(9, 20));
    assert!(!rect.contains(10, 19));
}

#[test]
fn chip_at_maps_pointer_to_chip_and_action() {
    let layout = layout();
    assert_eq!(layout.chip_at(120, 720), Some((0, ChipAction::Command("ls"))));
    assert_eq!(layout.chip_at(200, 700), Some((1, ChipAction::Drives)));
}

#[test]
fn chip_at_rejects_edges_gaps_and_outside() {
    let layout = layout();
    assert_eq!(layout.chip_at(99, 720), None);
    assert_eq!(layout.chip_at(180, 720), None);
    assert_eq!(layout.chip_at(185, 720), None);
    assert_eq!(layout.chip_at(120, 740), None);
    assert_eq!(layout.chip_at(120, 699), None);
}

#[test]
fn home_at_matches_button_rect() {
    let layout = layout();
    assert!(layout.home_at(560, 20));
    assert!(layout.home_at(719, 55));
    assert!(!layout.home_at(720, 40));
    assert!(!layout.home_at(640, 19));
}

#[test]
fn hover_prefers_home_and_needs_dashboard_for_chips() {
    let layout = layout();
    assert_eq!(layout.hover_at(true, 600, 30), Some(Hover::Home));
    assert_eq!(layout.hover_at(false, 600, 30), Some(Hover::Home));
    assert_eq!(layout.hover_at(true, 120, 720), Some(Hover::Chip(0)));
    assert_eq!(layout.hover_at(false, 120, 720), None);
    assert_eq!(layout.hover_at(true, 185, 720), None);
}

#[test]
fn chip_region_adds_margin_around_chip() {
    let layout = layout();
    assert_eq!(layout.chip_region(0), Some(Rect::new(97, 697, 86, 46)));
    assert_eq!(layout.chip_region(1), Some(Rect::new(187, 697, 96, 46)));
    assert_eq!(layout.chip_region(2), None);
}

#[test]
fn band_covers_every_chip_with_margin() {
    let layout = layout();
    assert_eq!(layout.band(), Some(Rect::new(97, 697, 186, 46)));
}

#[test]
fn union_covers_both_rects() {
    let a = Rect::new(10, 10, 20, 20);
    let b = Rect::new(50, 5, 10, 40);
    assert_eq!(a.union(&b), Rect::new(10, 5, 50, 40));
    assert_eq!(a.union(&b), b.union(&a));
}

#[test]
fn intersects_detects_overlap_only() {
    let rect = Rect::new(0, 0, 10, 10);
    assert!(rect.intersects(&Rect::new(9, 9, 5, 5)));
    assert!(!rect.intersects(&Rect::new(10, 0, 5, 5)));
    assert!(!rect.intersects(&Rect::new(0, 10, 5, 5)));
}

#[test]
fn empty_layout_has_no_band_or_chip() {
    let layout = Layout {
        chips: Vec::new(),
        home: Rect::new(0, 0, 10, 10),
        home_text_w: 8,
        margin: 2,
    };
    assert_eq!(layout.band(), None);
    assert_eq!(layout.chip_at(0, 0), None);
    assert_eq!(layout.hover_at(true, 0, 0), Some(Hover::Home));
}
