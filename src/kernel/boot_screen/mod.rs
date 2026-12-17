mod layout;
mod ring;
mod widgets;

use crate::kernel::drivers::display::KernelDisplay;
use crate::kernel::ui::Metrics;
use crate::kernel::utils::bootlog;
use embedded_graphics::pixelcolor::Rgb888;

pub const BG: Rgb888 = Rgb888::new(17, 17, 27);
pub const ACCENT: Rgb888 = Rgb888::new(137, 220, 235);
pub const WHITE: Rgb888 = Rgb888::new(245, 247, 255);
pub const DIM: Rgb888 = Rgb888::new(108, 112, 134);
pub const FOOTER_DIM: Rgb888 = Rgb888::new(74, 77, 96);
pub const DEEP: Rgb888 = Rgb888::new(34, 48, 74);
pub const TRACK: Rgb888 = Rgb888::new(49, 50, 68);
pub const HEAD: Rgb888 = Rgb888::new(255, 255, 255);
pub const GLOW_NEAR: Rgb888 = Rgb888::new(62, 106, 120);

pub const TITLE_LEFT: &str = "Mind";
pub const TITLE_RIGHT: &str = "OS";
pub const HINT: &str = "Hold SHIFT now for verbose diagnostics | F11 for recovery";
pub const FOOTER: &str = concat!(
    "Mind OS ",
    env!("CARGO_PKG_VERSION"),
    " | GPL-3.0-only | (C) 2026 Andrii Diakun"
);
pub const FINAL_LABEL: &str = "System starting";

pub const STAGES: [&str; 4] = [
    "Initializing hardware",
    "Mapping memory",
    "Scanning devices",
    "Mounting filesystem",
];

pub const STAGE_RATIO: [i32; 4] = [40, 60, 80, 100];

pub struct BootScreen {
    ui: Metrics,
    screen_w: i32,
    screen_h: i32,
    verbose: bool,
    painted: bool,
    last_ratio: i32,
    log_revision: u32,
    layout: layout::Layout,
}

impl BootScreen {
    pub fn new(ui: Metrics, screen_w: i32, screen_h: i32, verbose: bool) -> Self {
        let layout = layout::Layout::compute(ui, screen_w, screen_h, verbose);
        Self {
            ui,
            screen_w,
            screen_h,
            verbose,
            painted: false,
            last_ratio: -1,
            log_revision: u32::MAX,
            layout,
        }
    }

    pub fn set_verbose(&mut self, verbose: bool) {
        if self.verbose == verbose {
            return;
        }
        self.verbose = verbose;
        self.painted = false;
    }

    pub fn draw(&mut self, display: &mut KernelDisplay, ratio: i32, frame_angle: u8) {
        let ratio = ratio.clamp(0, 100);
        let full = !self.painted;
        let mut progressed = false;
        if full {
            self.layout = layout::Layout::compute(self.ui, self.screen_w, self.screen_h, self.verbose);
            display.clear(BG);
            widgets::paint_frame(display, self.ui, &self.layout, ratio);
            self.painted = true;
            self.last_ratio = ratio;
        } else if ratio != self.last_ratio {
            widgets::paint_progress(display, self.ui, &self.layout, ratio);
            self.last_ratio = ratio;
            progressed = true;
        }

        let mut log_painted = false;
        if self.verbose {
            let revision = bootlog::revision();
            if full || revision != self.log_revision {
                widgets::paint_log(display, &self.layout);
                self.log_revision = revision;
                log_painted = true;
            }
        }

        ring::paint(display, self.ui, &self.layout, frame_angle);

        if full {
            display.flush_all();
        } else {
            let clear = self.layout.ring_clear;
            display.flush_rect_i32(clear.x, clear.y, clear.w, clear.h);
            if progressed {
                let bar = self.layout.bar_clear;
                display.flush_rect_i32(bar.x, bar.y, bar.w, bar.h);
                if self.layout.show_checklist {
                    let list = self.layout.checklist_clear;
                    display.flush_rect_i32(list.x, list.y, list.w, list.h);
                }
            }
            if log_painted {
                if let Some(log) = self.layout.log {
                    let area = layout::Area::new(
                        log.x - 8,
                        log.y - log.row_h,
                        log.w + 16,
                        (log.rows as i32 + 1) * log.row_h + 8,
                    );
                    display.flush_rect_i32(area.x, area.y, area.w, area.h);
                }
            }
        }
    }
}
