use super::layout::{self, bar_glow, Area, Layout};
use super::{
    ACCENT, BG, DIM, FINAL_LABEL, FOOTER, FOOTER_DIM, GLOW_NEAR, HINT, STAGES, TITLE_LEFT, TITLE_RIGHT,
    TRACK, WHITE,
};
use crate::kernel::boot_gfx::blend_u8;
use crate::kernel::drivers::display::KernelDisplay;
use crate::kernel::ui::Metrics;
use crate::kernel::utils::bootlog;
use crate::kernel::utils::text::wrap_line;
use alloc::string::String;
use alloc::vec::Vec;
use embedded_graphics::geometry::{Point, Size};
use embedded_graphics::mono_font::{ascii::FONT_10X20, ascii::FONT_6X10, MonoTextStyle};
use embedded_graphics::pixelcolor::Rgb888;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::{
    Circle, Line, PrimitiveStyleBuilder, Rectangle, RoundedRectangle,
};
use embedded_graphics::text::Text;
use u8g2_fonts::fonts::{u8g2_font_logisoso46_tf, u8g2_font_logisoso58_tf};
use u8g2_fonts::U8g2TextStyle;

const SMALL_CHAR_W: i32 = 6;

pub fn paint_frame(display: &mut KernelDisplay, ui: Metrics, layout: &Layout, ratio: i32) {
    paint_title(display, layout);
    paint_bar(display, layout, ratio);
    if layout.show_checklist {
        paint_checklist(display, ui, layout, ratio);
        paint_status(display, layout, ratio);
    }
    if let Some(hint) = layout.hint {
        small_text(display, HINT, hint, DIM);
    }
    small_text(display, FOOTER, layout.footer, FOOTER_DIM);
}

pub fn paint_progress(display: &mut KernelDisplay, ui: Metrics, layout: &Layout, ratio: i32) {
    clear(display, layout.bar_clear);
    paint_bar(display, layout, ratio);
    if layout.show_checklist {
        clear(display, layout.checklist_clear);
        paint_checklist(display, ui, layout, ratio);
        paint_status(display, layout, ratio);
    }
}

pub fn paint_log(display: &mut KernelDisplay, layout: &Layout) {
    let Some(log) = layout.log else {
        return;
    };
    if log.rows == 0 {
        return;
    }
    let area = Area::new(
        log.x - 8,
        log.y - log.row_h,
        log.w + 16,
        (log.rows as i32 + 1) * log.row_h + 8,
    );
    clear(display, area);

    let max_chars = (log.w / SMALL_CHAR_W).max(1) as usize;
    let mut lines: Vec<String> = Vec::new();
    for line in bootlog::recent(log.rows.saturating_mul(8).min(bootlog::CAPACITY)) {
        lines.extend(wrap_line(&line, max_chars));
    }
    let start = lines.len().saturating_sub(log.rows);
    let style = MonoTextStyle::new(&FONT_6X10, DIM);
    for (row, line) in lines[start..].iter().enumerate() {
        let baseline = log.y + row as i32 * log.row_h;
        let _ = Text::new(line.as_str(), Point::new(log.x, baseline), style).draw(display);
    }
}

fn clear(display: &mut KernelDisplay, area: Area) {
    display.fill_rect_i32(area.x, area.y, area.w, area.h, BG);
}

fn small_text(display: &mut KernelDisplay, text: &str, at: Point, color: Rgb888) {
    let style = MonoTextStyle::new(&FONT_6X10, color);
    let _ = Text::new(text, at, style).draw(display);
}

fn paint_title(display: &mut KernelDisplay, layout: &Layout) {
    if layout.title_large {
        let left = U8g2TextStyle::new(u8g2_font_logisoso58_tf, WHITE);
        let right = U8g2TextStyle::new(u8g2_font_logisoso58_tf, WHITE);
        let _ = Text::new(TITLE_LEFT, layout.title, left).draw(display);
        let _ = Text::new(TITLE_RIGHT, layout.title_right, right).draw(display);
    } else {
        let left = U8g2TextStyle::new(u8g2_font_logisoso46_tf, WHITE);
        let right = U8g2TextStyle::new(u8g2_font_logisoso46_tf, WHITE);
        let _ = Text::new(TITLE_LEFT, layout.title, left).draw(display);
        let _ = Text::new(TITLE_RIGHT, layout.title_right, right).draw(display);
    }
}

fn paint_bar(display: &mut KernelDisplay, layout: &Layout, ratio: i32) {
    let area = layout.bar;
    if area.w <= 0 || area.h <= 0 {
        return;
    }
    let radius = (area.h / 2).max(1);
    paint_bar_glow(display, area, radius);
    fill_rounded(display, area, radius, TRACK);

    let filled = area.w * ratio.clamp(0, 100) / 100;
    if filled > 1 {
        let fill = Area::new(area.x, area.y, filled, area.h);
        fill_rounded(display, fill, (area.h / 2).min(filled / 2), ACCENT);
    }
}

fn paint_bar_glow(display: &mut KernelDisplay, area: Area, radius: i32) {
    let extent = bar_glow(area.h);
    for step in (1..=extent).rev() {
        let level = (extent - step) * 255 / extent;
        let alpha = (level * 210 / 255) as u8;
        let color = Rgb888::new(
            blend_u8(BG.r(), GLOW_NEAR.r(), alpha),
            blend_u8(BG.g(), GLOW_NEAR.g(), alpha),
            blend_u8(BG.b(), GLOW_NEAR.b(), alpha),
        );
        fill_rounded(display, area.inflate(step), radius + step, color);
    }
}

fn fill_rounded(display: &mut KernelDisplay, area: Area, radius: i32, color: Rgb888) {
    if area.w <= 0 || area.h <= 0 {
        return;
    }
    let radius = radius.max(0).min(area.w / 2).min(area.h / 2) as u32;
    let rect = Rectangle::new(
        Point::new(area.x, area.y),
        Size::new(area.w as u32, area.h as u32),
    );
    let shape = RoundedRectangle::with_equal_corners(rect, Size::new(radius, radius));
    let style = PrimitiveStyleBuilder::new().fill_color(color).build();
    let _ = shape.into_styled(style).draw(display);
}

fn paint_checklist(display: &mut KernelDisplay, ui: Metrics, layout: &Layout, ratio: i32) {
    let radius = ui.scale(6).clamp(5, 9);
    let text_x = layout.list_x;
    let marker_cx = layout.list_x + layout.bar.w - radius;
    let completed = layout::completed_stages(ratio);
    let current = layout::current_stage(ratio);

    for (index, stage) in STAGES.iter().enumerate() {
        let baseline = layout.list_y + index as i32 * layout.list_row;
        let marker_cy = baseline - ui.scale(6);
        let state = if index < completed {
            Marker::Done
        } else if Some(index) == current {
            Marker::Current
        } else {
            Marker::Pending
        };
        paint_marker(display, marker_cx, marker_cy, radius, state);
        let color = match state {
            Marker::Done => WHITE,
            Marker::Current => WHITE,
            Marker::Pending => DIM,
        };
        let style = MonoTextStyle::new(&FONT_10X20, color);
        let _ = Text::new(*stage, Point::new(text_x, baseline), style).draw(display);
    }
}

fn paint_status(display: &mut KernelDisplay, layout: &Layout, ratio: i32) {
    if ratio < 100 {
        return;
    }
    let style = MonoTextStyle::new(&FONT_10X20, WHITE);
    let _ = Text::new(FINAL_LABEL, Point::new(layout.list_x, layout.status_y), style).draw(display);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Marker {
    Done,
    Current,
    Pending,
}

fn paint_marker(display: &mut KernelDisplay, cx: i32, cy: i32, radius: i32, state: Marker) {
    let top_left = Point::new(cx - radius, cy - radius);
    let diameter = (radius * 2) as u32;
    match state {
        Marker::Done => {
            let fill = PrimitiveStyleBuilder::new().fill_color(ACCENT).build();
            let _ = Circle::new(top_left, diameter).into_styled(fill).draw(display);
            let stroke = PrimitiveStyleBuilder::new()
                .stroke_color(BG)
                .stroke_width(2)
                .build();
            let _ = Line::new(
                Point::new(cx - radius / 2, cy),
                Point::new(cx - 1, cy + radius / 2),
            )
            .into_styled(stroke)
            .draw(display);
            let _ = Line::new(
                Point::new(cx - 1, cy + radius / 2),
                Point::new(cx + radius / 2 + 1, cy - radius / 2),
            )
            .into_styled(stroke)
            .draw(display);
        }
        Marker::Current => {
            let stroke = PrimitiveStyleBuilder::new()
                .stroke_color(ACCENT)
                .stroke_width(2)
                .build();
            let _ = Circle::new(top_left, diameter).into_styled(stroke).draw(display);
            let dot = PrimitiveStyleBuilder::new().fill_color(ACCENT).build();
            let _ = Circle::new(Point::new(cx - 2, cy - 2), 4)
                .into_styled(dot)
                .draw(display);
        }
        Marker::Pending => {
            let stroke = PrimitiveStyleBuilder::new()
                .stroke_color(DIM)
                .stroke_width(1)
                .build();
            let _ = Circle::new(top_left, diameter).into_styled(stroke).draw(display);
        }
    }
}
