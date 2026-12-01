use super::{FOOTER, HINT, STAGES, STAGE_RATIO, TITLE_LEFT, TITLE_RIGHT};
use crate::kernel::ui::Metrics;
use embedded_graphics::geometry::Point;
use u8g2_fonts::fonts::{u8g2_font_logisoso46_tf, u8g2_font_logisoso58_tf};
use u8g2_fonts::types::VerticalPosition;
use u8g2_fonts::FontRenderer;

const SMALL_CHAR_W: i32 = 6;
const LARGE_TITLE_MIN_H: i32 = 900;
const TITLE_GAP: i32 = 14;
const FULL_BAR_PERCENT: i32 = 28;
const FULL_BAR_MIN_W: i32 = 240;
const FULL_BAR_MAX_W: i32 = 900;

#[derive(Clone, Copy)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn inflate(self, margin: i32) -> Self {
        Self {
            x: self.x - margin,
            y: self.y - margin,
            w: self.w + margin * 2,
            h: self.h + margin * 2,
        }
    }
}

#[derive(Clone, Copy)]
pub struct LogArea {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub rows: usize,
    pub row_h: i32,
}

pub struct Layout {
    pub ring_cx: i32,
    pub ring_cy: i32,
    pub ring_r: i32,
    pub ring_clear: Area,
    pub title: Point,
    pub title_right: Point,
    pub title_large: bool,
    pub bar: Area,
    pub bar_clear: Area,
    pub list_x: i32,
    pub list_y: i32,
    pub list_row: i32,
    pub status_y: i32,
    pub checklist_clear: Area,
    pub hint: Option<Point>,
    pub footer: Point,
    pub log: Option<LogArea>,
    pub show_checklist: bool,
}

impl Layout {
    pub fn compute(ui: Metrics, screen_w: i32, screen_h: i32, verbose: bool) -> Self {
        if verbose {
            Self::verbose(ui, screen_w, screen_h)
        } else {
            Self::full(ui, screen_w, screen_h)
        }
    }

    fn full(ui: Metrics, screen_w: i32, screen_h: i32) -> Self {
        let ring_r = (screen_h * 12 / 100).clamp(24, 180);
        let ring_cy = screen_h * 30 / 100;
        let ring_margin = ring_r / 4 + 6;
        let ring_clear = Area::new(
            screen_w / 2 - ring_r - ring_margin,
            ring_cy - ring_r - ring_margin,
            (ring_r + ring_margin) * 2,
            (ring_r + ring_margin) * 2,
        );

        let title_large = screen_h >= LARGE_TITLE_MIN_H;
        let gap = ui.scale(TITLE_GAP);
        let left_w = title_width(title_large, TITLE_LEFT);
        let right_w = title_width(title_large, TITLE_RIGHT);
        let title_x = (screen_w - (left_w + gap + right_w)) / 2;
        let title_y = screen_h * 55 / 100;
        let title = Point::new(title_x, title_y);
        let title_right = Point::new(title_x + left_w + gap, title_y);

        let bar_w = (screen_w * FULL_BAR_PERCENT / 100).clamp(FULL_BAR_MIN_W, FULL_BAR_MAX_W);
        let bar_h = (screen_h / 40).clamp(8, 26);
        let bar = Area::new((screen_w - bar_w) / 2, screen_h * 69 / 100, bar_w, bar_h);
        let bar_glow = bar_glow(bar_h);
        let bar_clear = bar.inflate(bar_glow + 4);

        let footer_y = screen_h - ui.scale(10);
        let hint_y = footer_y - ui.scale(22);
        let block_top = bar.y + bar.h + ui.scale(24);
        let block_bottom = hint_y - ui.scale(8);
        let list_row = ((block_bottom - block_top) / 6).clamp(12, ui.scale(34).max(20));
        let list_y = block_top + list_row;
        let status_y = list_y + list_row * STAGES.len() as i32;
        let list_x = bar.x;
        let checklist_clear = Area::new(
            list_x - ui.scale(8),
            list_y - list_row,
            bar_w + ui.scale(16),
            list_row * (STAGES.len() as i32 + 1) + ui.scale(8),
        );

        let hint = Point::new((screen_w - HINT.len() as i32 * SMALL_CHAR_W) / 2, hint_y);
        let footer = Point::new(
            (screen_w - FOOTER.len() as i32 * SMALL_CHAR_W) / 2,
            footer_y,
        );

        Self {
            ring_cx: screen_w / 2,
            ring_cy,
            ring_r,
            ring_clear,
            title,
            title_right,
            title_large,
            bar,
            bar_clear,
            list_x,
            list_y,
            list_row,
            status_y,
            checklist_clear,
            hint: Some(hint),
            footer,
            log: None,
            show_checklist: true,
        }
    }

    fn verbose(ui: Metrics, screen_w: i32, screen_h: i32) -> Self {
        let ring_r = ui.scale(40).clamp(24, 64);
        let ring_cx = ui.scale(84);
        let ring_cy = ui.scale(70);
        let ring_margin = ring_r / 4 + 6;
        let ring_clear = Area::new(
            ring_cx - ring_r - ring_margin,
            ring_cy - ring_r - ring_margin,
            (ring_r + ring_margin) * 2,
            (ring_r + ring_margin) * 2,
        );

        let title_x = ring_cx + ring_r + ui.scale(30);
        let gap = ui.scale(TITLE_GAP);
        let left_w = title_width(false, TITLE_LEFT);
        let title_y = ring_cy + ui.scale(8);
        let title = Point::new(title_x, title_y);
        let title_right = Point::new(title_x + left_w + gap, title_y);
        let bar_w = (screen_w - title_x - ui.scale(80)).max(120);
        let bar_h = (screen_h / 140).clamp(5, 9);
        let bar = Area::new(title_x, ring_cy + ui.scale(22), bar_w, bar_h);
        let bar_glow = bar_glow(bar_h);
        let bar_clear = bar.inflate(bar_glow + 4);

        let footer_y = screen_h - ui.scale(10);
        let log_x = ui.scale(40);
        let log_w = (screen_w - log_x * 2).max(120);
        let log_y = (ring_cy + ring_r + ui.scale(26)).max(ui.scale(150));
        let row_h = (screen_h * 15 / 1000).clamp(11, 18);
        let rows = ((footer_y - ui.scale(24) - log_y) / row_h).max(0) as usize;

        let footer = Point::new(
            (screen_w - FOOTER.len() as i32 * SMALL_CHAR_W) / 2,
            footer_y,
        );

        Self {
            ring_cx,
            ring_cy,
            ring_r,
            ring_clear,
            title,
            title_right,
            title_large: false,
            bar,
            bar_clear,
            list_x: 0,
            list_y: 0,
            list_row: 0,
            status_y: 0,
            checklist_clear: Area::new(0, 0, 0, 0),
            hint: None,
            footer,
            log: Some(LogArea {
                x: log_x,
                y: log_y,
                w: log_w,
                rows,
                row_h,
            }),
            show_checklist: false,
        }
    }
}

fn title_width(large: bool, text: &str) -> i32 {
    let dimensions = if large {
        FontRenderer::new::<u8g2_font_logisoso58_tf>().get_rendered_dimensions(
            text,
            Point::new(0, 0),
            VerticalPosition::Baseline,
        )
    } else {
        FontRenderer::new::<u8g2_font_logisoso46_tf>().get_rendered_dimensions(
            text,
            Point::new(0, 0),
            VerticalPosition::Baseline,
        )
    };
    dimensions.map(|d| d.advance.x).unwrap_or(0)
}

pub fn bar_glow(bar_h: i32) -> i32 {
    (bar_h * 45 / 100).clamp(4, 12)
}

pub fn completed_stages(ratio: i32) -> usize {
    STAGE_RATIO.iter().filter(|step| ratio >= **step).count()
}

pub fn current_stage(ratio: i32) -> Option<usize> {
    let completed = completed_stages(ratio);
    if completed < STAGES.len() {
        Some(completed)
    } else {
        None
    }
}
