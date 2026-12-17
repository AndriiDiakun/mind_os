use embedded_graphics::geometry::OriginDimensions;
use embedded_graphics::pixelcolor::Rgb888;

use crate::kernel::drivers::display::KernelDisplay;
use crate::kernel::utils::timer::uptime_ms;

const CURSOR_WIDTH: usize = 12;
const CURSOR_HEIGHT: usize = 16;
const CURSOR_SHADOW: usize = 1;
const CURSOR_PIXELS: usize = (CURSOR_WIDTH + CURSOR_SHADOW) * (CURSOR_HEIGHT + CURSOR_SHADOW);
const LOG_WINDOW_MS: u64 = 1000;
const REFERENCE_HEIGHT: i32 = 800;
const SPEED_PERCENT: i32 = 100;

const CURSOR_ROWS: [u16; CURSOR_HEIGHT] = [
    0b1000_0000_0000,
    0b1100_0000_0000,
    0b1110_0000_0000,
    0b1111_0000_0000,
    0b1111_1000_0000,
    0b1111_1100_0000,
    0b1111_1110_0000,
    0b1111_1111_0000,
    0b1111_1111_1000,
    0b1111_1111_1100,
    0b1111_1111_1110,
    0b1111_1110_0000,
    0b1111_0000_0000,
    0b1110_0000_0000,
    0b1101_1000_0000,
    0b0000_1100_0000,
];

const CURSOR_FILL: Rgb888 = Rgb888::new(248, 248, 252);
const CURSOR_SHADOW_COLOR: Rgb888 = Rgb888::new(24, 24, 32);

pub struct MouseLog {
    pub dx: i32,
    pub dy: i32,
    pub wheel: i32,
    pub reports: u32,
    pub saturated: u32,
}

pub struct Pointer {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    scale_num: i32,
    scale_den: i32,
    rest_x: i32,
    rest_y: i32,
    buttons: u8,
    log_dx: i32,
    log_dy: i32,
    log_wheel: i32,
    log_reports: u32,
    log_saturated: u32,
    log_started: u64,
    wheel: i32,
}

impl Pointer {
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            x: width / 2,
            y: height / 2,
            width,
            height,
            scale_num: height.max(1) * SPEED_PERCENT,
            scale_den: REFERENCE_HEIGHT * 100,
            rest_x: 0,
            rest_y: 0,
            buttons: 0,
            log_dx: 0,
            log_dy: 0,
            log_wheel: 0,
            log_reports: 0,
            log_saturated: 0,
            log_started: uptime_ms(),
            wheel: 0,
        }
    }

    pub fn apply(&mut self, dx: i32, dy: i32, wheel: i32) {
        self.log_dx = self.log_dx.saturating_add(dx);
        self.log_dy = self.log_dy.saturating_add(dy);
        self.log_wheel = self.log_wheel.saturating_add(wheel);
        self.wheel = self.wheel.saturating_add(wheel);
        let step_x = self.rescale(dx, true);
        let step_y = self.rescale(dy, false);
        self.x = (self.x + step_x).clamp(0, (self.width - 1).max(0));
        self.y = (self.y + step_y).clamp(0, (self.height - 1).max(0));
    }

    fn rescale(&mut self, delta: i32, horizontal: bool) -> i32 {
        if self.scale_num == self.scale_den {
            return delta;
        }
        let rest = if horizontal {
            &mut self.rest_x
        } else {
            &mut self.rest_y
        };
        let total = delta.saturating_mul(self.scale_num).saturating_add(*rest);
        let step = total / self.scale_den;
        *rest = total - step * self.scale_den;
        step
    }

    pub fn note(&mut self, reports: u32, saturated: u32) {
        self.log_reports = self.log_reports.saturating_add(reports);
        self.log_saturated = self.log_saturated.saturating_add(saturated);
    }

    pub fn set_buttons(&mut self, buttons: u8) {
        self.buttons = buttons;
    }

    pub fn take_wheel(&mut self) -> i32 {
        core::mem::take(&mut self.wheel)
    }

    pub fn x(&self) -> i32 {
        self.x
    }

    pub fn y(&self) -> i32 {
        self.y
    }

    pub fn buttons(&self) -> u8 {
        self.buttons
    }

    pub fn take_log(&mut self, now: u64) -> Option<MouseLog> {
        if now.wrapping_sub(self.log_started) < LOG_WINDOW_MS {
            return None;
        }
        self.log_started = now;
        let log = MouseLog {
            dx: self.log_dx,
            dy: self.log_dy,
            wheel: self.log_wheel,
            reports: self.log_reports,
            saturated: self.log_saturated,
        };
        self.log_dx = 0;
        self.log_dy = 0;
        self.log_wheel = 0;
        self.log_reports = 0;
        self.log_saturated = 0;
        if log.dx == 0 && log.dy == 0 {
            None
        } else {
            Some(log)
        }
    }
}

pub struct Cursor {
    rect: Option<(usize, usize, usize, usize)>,
    pixels: [u32; CURSOR_PIXELS],
}

impl Cursor {
    pub const fn new() -> Self {
        Self {
            rect: None,
            pixels: [0; CURSOR_PIXELS],
        }
    }

    pub fn restore(&mut self, display: &mut KernelDisplay) -> Option<(usize, usize, usize, usize)> {
        let (x, y, w, h) = self.rect.take()?;
        display.restore_rect(x, y, w, h, &self.pixels);
        Some((x, y, w, h))
    }

    pub fn intersects(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        let Some((cx, cy, cw, ch)) = self.rect else {
            return false;
        };
        let (cx, cy, cw, ch) = (cx as i32, cy as i32, cw as i32, ch as i32);
        x < cx + cw && cx < x + w && y < cy + ch && cy < y + h
    }

    pub fn draw(&mut self, display: &mut KernelDisplay, x: i32, y: i32) {
        let width = display.size().width as i32;
        let height = display.size().height as i32;
        let rect_w = CURSOR_WIDTH + CURSOR_SHADOW;
        let rect_h = CURSOR_HEIGHT + CURSOR_SHADOW;
        let origin_x = x.clamp(0, (width - rect_w as i32).max(0)) as usize;
        let origin_y = y.clamp(0, (height - rect_h as i32).max(0)) as usize;
        let (w, h) = display.save_rect(origin_x, origin_y, rect_w, rect_h, &mut self.pixels);
        if w == 0 || h == 0 {
            self.rect = None;
            return;
        }
        let rows = h.min(CURSOR_ROWS.len());
        for (row, bits) in CURSOR_ROWS.iter().enumerate().take(rows) {
            for col in 0..CURSOR_WIDTH.min(w) {
                if bits & (1 << (CURSOR_WIDTH - 1 - col)) == 0 {
                    continue;
                }
                display.fill_rect(
                    origin_x + col + CURSOR_SHADOW,
                    origin_y + row + CURSOR_SHADOW,
                    1,
                    1,
                    CURSOR_SHADOW_COLOR,
                );
            }
        }
        for (row, bits) in CURSOR_ROWS.iter().enumerate().take(rows) {
            for col in 0..CURSOR_WIDTH.min(w) {
                if bits & (1 << (CURSOR_WIDTH - 1 - col)) != 0 {
                    display.fill_rect(origin_x + col, origin_y + row, 1, 1, CURSOR_FILL);
                }
            }
        }
        display.flush_rect(origin_x, origin_y, w, h);
        self.rect = Some((origin_x, origin_y, w, h));
    }
}
