use super::layout::Layout;
use super::{ACCENT, BG, DEEP, HEAD};
use crate::kernel::boot_gfx::{arc_alpha, glow_alpha};
use crate::kernel::drivers::display::KernelDisplay;
use crate::kernel::ui::Metrics;
use crate::kernel::utils::math::{cos_q16, sin_q16};
use embedded_graphics::geometry::Point;
use embedded_graphics::pixelcolor::Rgb888;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::{Circle, PrimitiveStyleBuilder};

const ARC_SPAN: i32 = 20_000;
const HEAD_AHEAD: i32 = 1_400;
const HEAD_CORE: i32 = 3;
const TAIL_DIM: u16 = 80;
const GLOW_MAX_ALPHA: u16 = 96;
const FIXED_SHIFT: i32 = 10;

pub fn paint(display: &mut KernelDisplay, ui: Metrics, layout: &Layout, frame_angle: u8) {
    let clear = layout.ring_clear;
    display.fill_rect_i32(clear.x, clear.y, clear.w, clear.h, BG);

    let cx = layout.ring_cx;
    let cy = layout.ring_cy;
    let radius = layout.ring_r;
    paint_track(display, cx, cy, radius);

    let samples = (radius * 16).clamp(960, 3_072);
    let extent = (radius / 4).clamp(ui.scale(10), ui.scale(32));
    let head = (frame_angle as u16).wrapping_mul(256);

    for index in 0..samples {
        let angle = (index as u32 * 65_536 / samples as u32) as u16;
        let cos = cos_q16(angle);
        let sin = sin_q16(angle);
        let behind = head.wrapping_sub(angle) as i32;

        if behind >= 0 {
            let alpha = arc_alpha(behind, ARC_SPAN);
            if alpha == 0 {
                continue;
            }
            blend_at(display, cx, cy, cos, sin, radius, ACCENT, alpha);
            blend_at(
                display,
                cx,
                cy,
                cos,
                sin,
                radius - 1,
                ACCENT,
                (alpha as u16 * TAIL_DIM / 255) as u8,
            );
            blend_at(
                display,
                cx,
                cy,
                cos,
                sin,
                radius + 1,
                ACCENT,
                (alpha as u16 * TAIL_DIM / 255) as u8,
            );
        }

        let halo = head_halo(behind);
        if halo == 0 {
            continue;
        }

        for distance in 1..=extent {
            let level = glow_alpha(distance, extent) as u16 * halo as u16 / 255;
            let lit = (level * GLOW_MAX_ALPHA / 255) as u8;
            if lit < 6 {
                continue;
            }
            add_splat(display, cx, cy, cos, sin, radius + distance, ACCENT, lit);
        }
    }

    paint_head(display, cx, cy, radius, head);
}

fn head_halo(behind: i32) -> u8 {
    if behind >= 0 {
        return arc_alpha(behind, ARC_SPAN);
    }
    let ahead = -behind;
    if ahead >= HEAD_AHEAD {
        return 0;
    }
    let inverse = (HEAD_AHEAD - ahead) as u32;
    (inverse * inverse * 255 / (HEAD_AHEAD * HEAD_AHEAD) as u32) as u8
}

fn paint_head(display: &mut KernelDisplay, cx: i32, cy: i32, radius: i32, head: u16) {
    let cos = cos_q16(head);
    let sin = sin_q16(head);
    let x = cx + cos * radius / 1024;
    let y = cy + sin * radius / 1024;
    let halo = PrimitiveStyleBuilder::new()
        .stroke_color(HEAD)
        .stroke_width(1)
        .build();
    let _ = Circle::new(
        Point::new(x - HEAD_CORE - 1, y - HEAD_CORE - 1),
        ((HEAD_CORE + 1) * 2) as u32,
    )
    .into_styled(halo)
    .draw(display);
    let core = PrimitiveStyleBuilder::new().fill_color(HEAD).build();
    let _ = Circle::new(
        Point::new(x - HEAD_CORE, y - HEAD_CORE),
        (HEAD_CORE * 2) as u32,
    )
    .into_styled(core)
    .draw(display);
}

fn paint_track(display: &mut KernelDisplay, cx: i32, cy: i32, radius: i32) {
    if radius <= 0 {
        return;
    }
    let style = PrimitiveStyleBuilder::new()
        .stroke_color(DEEP)
        .stroke_width(2)
        .build();
    let circle = Circle::new(
        Point::new(cx - radius, cy - radius),
        (radius * 2) as u32,
    );
    let _ = circle.into_styled(style).draw(display);
}

fn blend_at(
    display: &mut KernelDisplay,
    cx: i32,
    cy: i32,
    cos: i32,
    sin: i32,
    radius: i32,
    color: Rgb888,
    alpha: u8,
) {
    if alpha == 0 || radius <= 0 {
        return;
    }
    let x = cx + cos * radius / 1024;
    let y = cy + sin * radius / 1024;
    display.blend_pixel(x, y, color, alpha);
}

fn add_splat(
    display: &mut KernelDisplay,
    cx: i32,
    cy: i32,
    cos: i32,
    sin: i32,
    radius: i32,
    color: Rgb888,
    alpha: u8,
) {
    let xf = cx * 1024 + cos * radius;
    let yf = cy * 1024 + sin * radius;
    let x = xf >> FIXED_SHIFT;
    let y = yf >> FIXED_SHIFT;
    let fx = xf & 1023;
    let fy = yf & 1023;
    let alpha = alpha as i32;
    let weights = [
        (x, y, alpha * (1024 - fx) * (1024 - fy)),
        (x + 1, y, alpha * fx * (1024 - fy)),
        (x, y + 1, alpha * (1024 - fx) * fy),
        (x + 1, y + 1, alpha * fx * fy),
    ];
    for (px, py, weight) in weights {
        let value = (weight >> 20) as u8;
        if value > 0 {
            display.add_pixel(px, py, color, value);
        }
    }
}
