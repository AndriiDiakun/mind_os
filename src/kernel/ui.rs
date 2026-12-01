use embedded_graphics::geometry::Point;
use u8g2_fonts::fonts::{u8g2_font_10x20_t_cyrillic, u8g2_font_9x15_t_cyrillic};
use u8g2_fonts::types::VerticalPosition;
use u8g2_fonts::FontRenderer;

const BASE_W: i32 = 1280;
const BASE_H: i32 = 800;
const FIXED_ONE: i32 = 16;
const LARGE_FONT_SCALE: i32 = 18;
const GROW_NUM: i32 = 11;
const GROW_DEN: i32 = 10;

#[derive(Clone, Copy)]
pub struct Metrics {
    scale16: i32,
}

impl Metrics {
    pub fn compute(screen_w: i32, screen_h: i32) -> Self {
        let sx = screen_w.saturating_mul(FIXED_ONE) / BASE_W;
        let sy = screen_h.saturating_mul(FIXED_ONE) / BASE_H;
        let mut scale16 = sx.min(sy).max(FIXED_ONE);
        if scale16 > FIXED_ONE {
            scale16 = scale16 * GROW_NUM / GROW_DEN;
        }
        Self { scale16 }
    }

    pub fn scale(&self, v: i32) -> i32 {
        v * self.scale16 / FIXED_ONE
    }

    pub fn large_fonts(&self) -> bool {
        self.scale16 >= LARGE_FONT_SCALE
    }

    pub fn line_height(&self) -> i32 {
        if self.large_fonts() { 24 } else { 18 }
    }

    pub fn terminal_char_w(&self, ch: char) -> i32 {
        let mut buffer = [0u8; 4];
        self.terminal_text_width(ch.encode_utf8(&mut buffer))
    }

    pub fn terminal_text_width(&self, text: &str) -> i32 {
        let advance = if self.large_fonts() {
            FontRenderer::new::<u8g2_font_10x20_t_cyrillic>()
                .get_rendered_dimensions(text, Point::new(0, 0), VerticalPosition::Baseline)
        } else {
            FontRenderer::new::<u8g2_font_9x15_t_cyrillic>()
                .get_rendered_dimensions(text, Point::new(0, 0), VerticalPosition::Baseline)
        };
        advance.map(|d| d.advance.x).unwrap_or(0)
    }
}
