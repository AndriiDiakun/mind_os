use embedded_graphics::geometry::{OriginDimensions, Size};
use embedded_graphics::pixelcolor::Rgb888;
use embedded_graphics::prelude::*;
use mindos_common::palette;

const PIXEL_BYTES: usize = 4;
const MIN_WORD_PIXEL_BITS: u32 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelMask {
    shift: u8,
    bits: u8,
}

impl ChannelMask {
    pub const fn new(mask: u32) -> Self {
        if mask == 0 {
            return Self { shift: 0, bits: 0 };
        }
        let shift = mask.trailing_zeros();
        let bits = (mask >> shift).trailing_ones();
        if shift + bits > 32 {
            return Self { shift: 0, bits: 0 };
        }
        Self {
            shift: shift as u8,
            bits: bits as u8,
        }
    }

    pub const fn is_valid(self) -> bool {
        self.bits > 0
    }

    fn encode(self, value: u8) -> u32 {
        if self.bits == 0 {
            return 0;
        }
        let max = if self.bits >= 32 {
            u32::MAX
        } else {
            (1u32 << self.bits) - 1
        };
        let scaled = ((value as u64 * max as u64 + 127) / 255) as u32;
        scaled << self.shift
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelPixelFormat {
    Rgb,
    Bgr,
    Masked {
        red: ChannelMask,
        green: ChannelMask,
        blue: ChannelMask,
    },
}

impl KernelPixelFormat {
    pub fn from_masks(red: u32, green: u32, blue: u32) -> Self {
        Self::Masked {
            red: ChannelMask::new(red),
            green: ChannelMask::new(green),
            blue: ChannelMask::new(blue),
        }
    }

    pub fn is_supported(self) -> bool {
        match self {
            Self::Masked { red, green, blue } => {
                let total = red.bits as u32 + green.bits as u32 + blue.bits as u32;
                red.is_valid() && green.is_valid() && blue.is_valid() && total >= MIN_WORD_PIXEL_BITS
            }
            _ => true,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Rgb => "RGB",
            Self::Bgr => "BGR",
            Self::Masked { .. } => "bitmask",
        }
    }

    pub fn decode_word(self, word: u32) -> Rgb888 {
        match self {
            Self::Rgb => Rgb888::new(word as u8, (word >> 8) as u8, (word >> 16) as u8),
            Self::Bgr => Rgb888::new((word >> 16) as u8, (word >> 8) as u8, word as u8),
            Self::Masked { red, green, blue } => Rgb888::new(
                crate::kernel::boot_gfx::unpack_channel(word, red.shift, red.bits),
                crate::kernel::boot_gfx::unpack_channel(word, green.shift, green.bits),
                crate::kernel::boot_gfx::unpack_channel(word, blue.shift, blue.bits),
            ),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FrameBufferConfig {
    pub base: *mut u8,
    pub size: usize,
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    pub format: KernelPixelFormat,
}

impl FrameBufferConfig {
    pub fn frame_bytes(&self) -> usize {
        self.stride.saturating_mul(self.height).saturating_mul(PIXEL_BYTES)
    }

    pub fn pixel_word(&self, color: Rgb888) -> u32 {
        let (r, g, b) = (color.r(), color.g(), color.b());
        match self.format {
            KernelPixelFormat::Rgb => (r as u32) | ((g as u32) << 8) | ((b as u32) << 16),
            KernelPixelFormat::Bgr => (b as u32) | ((g as u32) << 8) | ((r as u32) << 16),
            KernelPixelFormat::Masked { red, green, blue } => {
                red.encode(r) | green.encode(g) | blue.encode(b)
            }
        }
    }
}

#[inline]
unsafe fn store_pixel(base: *mut u8, offset: usize, word: u32) {
    core::ptr::write_unaligned(base.add(offset) as *mut u32, word);
}

const CYAN_X: i32 = 840;
const CYAN_Y: i32 = 220;
const BLUE_X: i32 = 140;
const BLUE_Y: i32 = 900;
const GLOW_R2: u32 = 1 << 18;
const CYAN_STRENGTH: u32 = 46;
const BLUE_STRENGTH: u32 = 58;
const GLOW_TABLE_SIDE: usize = 64;

#[inline(always)]
fn glow_alpha_shift(distance: u32, limit: u32, strength: u32) -> u32 {
    if distance >= limit {
        0
    } else {
        ((limit - distance) * strength) >> 18
    }
}

const fn mix_const(base: u8, glow: u8, alpha: u32) -> u8 {
    let value = base as u32 * (255 - alpha) + glow as u32 * alpha;
    ((value + 127) / 255) as u8
}

const fn build_glow_table() -> [u32; GLOW_TABLE_SIDE * GLOW_TABLE_SIDE] {
    let base = palette::BACKGROUND;
    let mut table = [0u32; GLOW_TABLE_SIDE * GLOW_TABLE_SIDE];
    let mut cyan = 0usize;
    while cyan < GLOW_TABLE_SIDE {
        let mut blue = 0usize;
        while blue < GLOW_TABLE_SIDE {
            let mut r = mix_const(base.r, palette::GLOW_CYAN.r, cyan as u32);
            let mut g = mix_const(base.g, palette::GLOW_CYAN.g, cyan as u32);
            let mut b = mix_const(base.b, palette::GLOW_CYAN.b, cyan as u32);
            r = mix_const(r, palette::GLOW_BLUE.r, blue as u32);
            g = mix_const(g, palette::GLOW_BLUE.g, blue as u32);
            b = mix_const(b, palette::GLOW_BLUE.b, blue as u32);
            table[cyan * GLOW_TABLE_SIDE + blue] =
                (r as u32) | ((g as u32) << 8) | ((b as u32) << 16);
            blue += 1;
        }
        cyan += 1;
    }
    table
}

static GLOW_TABLE: [u32; GLOW_TABLE_SIDE * GLOW_TABLE_SIDE] = build_glow_table();

#[inline(always)]
fn glow_word(packed: u32, format: KernelPixelFormat) -> u32 {
    match format {
        KernelPixelFormat::Rgb => packed,
        KernelPixelFormat::Bgr => {
            ((packed & 0x0000_00FF) << 16)
                | (packed & 0x0000_FF00)
                | ((packed & 0x00FF_0000) >> 16)
        }
        KernelPixelFormat::Masked { red, green, blue } => {
            red.encode(packed as u8)
                | green.encode(((packed >> 8) & 0xFF) as u8)
                | blue.encode(((packed >> 16) & 0xFF) as u8)
        }
    }
}

pub struct KernelDisplay {
    fb: FrameBufferConfig,
    backbuffer: Option<*mut u8>,
}

impl KernelDisplay {
    pub fn new(fb: FrameBufferConfig, backbuffer: Option<*mut u8>) -> Self {
        Self { fb, backbuffer }
    }

    #[inline(always)]
    fn draw_ptr(&self) -> *mut u8 {
        self.backbuffer.unwrap_or(self.fb.base)
    }

    pub fn clear(&mut self, color: Rgb888) {
        let word = self.fb.pixel_word(color);
        let ptr = self.draw_ptr();
        let stride_bytes = self.fb.stride * PIXEL_BYTES;

        for y in 0..self.fb.height {
            let row = y * stride_bytes;
            for x in 0..self.fb.width {
                unsafe {
                    store_pixel(ptr, row + x * PIXEL_BYTES, word);
                }
            }
        }
    }

    pub fn fill_background(&mut self) {
        self.fill_background_rect(0, 0, self.fb.width, self.fb.height);
    }

    pub fn fill_background_rect(&mut self, x: usize, y: usize, w: usize, h: usize) {
        let active = crate::kernel::terminal::theme::active();
        if !active.gradient {
            self.fill_rect(x, y, w, h, active.background);
            return;
        }
        let ptr = self.draw_ptr();
        let stride_bytes = self.fb.stride * PIXEL_BYTES;
        let max_y = y.saturating_add(h).min(self.fb.height);
        let max_x = x.saturating_add(w).min(self.fb.width);
        let scale_x = ((1024u64 << 16) / self.fb.width.max(1) as u64) as u64;
        let scale_y = ((1024u64 << 16) / self.fb.height.max(1) as u64) as u64;
        let format = self.fb.format;
        for cy in y..max_y {
            let ny = ((cy as u64 * scale_y) >> 16) as i32;
            let dy_cyan = ny - CYAN_Y;
            let dy_blue = ny - BLUE_Y;
            let dy_cyan_sq = (dy_cyan * dy_cyan) as u32;
            let dy_blue_sq = (dy_blue * dy_blue) as u32;
            let mut offset = cy * stride_bytes + x * PIXEL_BYTES;
            let mut nx_fixed = x as u64 * scale_x;
            for _ in x..max_x {
                let nx = (nx_fixed >> 16) as i32;
                let dx_cyan = nx - CYAN_X;
                let dx_blue = nx - BLUE_X;
                let cyan = glow_alpha_shift(
                    (dx_cyan * dx_cyan) as u32 + dy_cyan_sq,
                    GLOW_R2,
                    CYAN_STRENGTH,
                ) as usize;
                let blue = glow_alpha_shift(
                    (dx_blue * dx_blue) as u32 + dy_blue_sq,
                    GLOW_R2,
                    BLUE_STRENGTH,
                ) as usize;
                let packed = GLOW_TABLE[cyan * GLOW_TABLE_SIDE + blue];
                let word = glow_word(packed, format);
                unsafe {
                    store_pixel(ptr, offset, word);
                }
                offset += PIXEL_BYTES;
                nx_fixed += scale_x;
            }
        }
    }

    pub fn fill_background_rect_i32(&mut self, x: i32, y: i32, w: i32, h: i32) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = x.saturating_add(w).min(self.fb.width as i32);
        let y1 = y.saturating_add(h).min(self.fb.height as i32);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.fill_background_rect(
            x0 as usize,
            y0 as usize,
            (x1 - x0) as usize,
            (y1 - y0) as usize,
        );
    }

    pub fn fill_rect(&mut self, x: usize, y: usize, w: usize, h: usize, color: Rgb888) {
        let word = self.fb.pixel_word(color);
        let ptr = self.draw_ptr();
        let stride_bytes = self.fb.stride * PIXEL_BYTES;
        let max_y = (y + h).min(self.fb.height);
        let max_x = (x + w).min(self.fb.width);

        for cy in y..max_y {
            let row = cy * stride_bytes + x * PIXEL_BYTES;
            for cx in x..max_x {
                unsafe {
                    store_pixel(ptr, row + (cx - x) * PIXEL_BYTES, word);
                }
            }
        }
    }

    pub fn fill_rect_i32(&mut self, x: i32, y: i32, w: i32, h: i32, color: Rgb888) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = x.saturating_add(w).min(self.fb.width as i32);
        let y1 = y.saturating_add(h).min(self.fb.height as i32);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.fill_rect(
            x0 as usize,
            y0 as usize,
            (x1 - x0) as usize,
            (y1 - y0) as usize,
            color,
        );
    }

    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, color: Rgb888, alpha: u8) {
        if alpha == 0 {
            return;
        }
        if x < 0 || y < 0 {
            return;
        }
        let (x, y) = (x as usize, y as usize);
        if x >= self.fb.width || y >= self.fb.height {
            return;
        }
        let offset = (y * self.fb.stride + x) * PIXEL_BYTES;
        let ptr = self.draw_ptr();
        let word = unsafe { core::ptr::read_unaligned(ptr.add(offset) as *const u32) };
        let dst = self.fb.format.decode_word(word);
        let mixed = Rgb888::new(
            crate::kernel::boot_gfx::blend_u8(dst.r(), color.r(), alpha),
            crate::kernel::boot_gfx::blend_u8(dst.g(), color.g(), alpha),
            crate::kernel::boot_gfx::blend_u8(dst.b(), color.b(), alpha),
        );
        let out = self.fb.pixel_word(mixed);
        unsafe {
            store_pixel(ptr, offset, out);
        }
    }

    #[inline]
    pub fn add_pixel(&mut self, x: i32, y: i32, color: Rgb888, alpha: u8) {
        if alpha == 0 {
            return;
        }
        if x < 0 || y < 0 {
            return;
        }
        let (x, y) = (x as usize, y as usize);
        if x >= self.fb.width || y >= self.fb.height {
            return;
        }
        let offset = (y * self.fb.stride + x) * PIXEL_BYTES;
        let ptr = self.draw_ptr();
        let word = unsafe { core::ptr::read_unaligned(ptr.add(offset) as *const u32) };
        let dst = self.fb.format.decode_word(word);
        let mixed = Rgb888::new(
            crate::kernel::boot_gfx::add_u8(dst.r(), color.r(), alpha),
            crate::kernel::boot_gfx::add_u8(dst.g(), color.g(), alpha),
            crate::kernel::boot_gfx::add_u8(dst.b(), color.b(), alpha),
        );
        let out = self.fb.pixel_word(mixed);
        unsafe {
            store_pixel(ptr, offset, out);
        }
    }

    pub fn flush_rect_i32(&self, x: i32, y: i32, w: i32, h: i32) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = x.saturating_add(w).min(self.fb.width as i32);
        let y1 = y.saturating_add(h).min(self.fb.height as i32);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.flush_rect(
            x0 as usize,
            y0 as usize,
            (x1 - x0) as usize,
            (y1 - y0) as usize,
        );
    }

    pub fn flush_rect(&self, x: usize, y: usize, w: usize, h: usize) {
        if let Some(back_ptr) = self.backbuffer {
            let stride_bytes = self.fb.stride * PIXEL_BYTES;
            let max_x = (x + w).min(self.fb.width);
            let max_y = (y + h).min(self.fb.height);
            if x >= max_x || y >= max_y {
                return;
            }
            let copy_bytes = (max_x - x) * PIXEL_BYTES;

            for cy in y..max_y {
                let row_offset = cy * stride_bytes + (x * PIXEL_BYTES);
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        back_ptr.add(row_offset),
                        self.fb.base.add(row_offset),
                        copy_bytes,
                    );
                }
            }
        }
    }

    pub fn flush_all(&self) {
        if let Some(back_ptr) = self.backbuffer {
            let bytes = self.fb.frame_bytes().min(self.fb.size);
            unsafe {
                core::ptr::copy_nonoverlapping(back_ptr, self.fb.base, bytes);
            }
        }
    }

    pub fn save_rect(
        &self,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        out: &mut [u32],
    ) -> (usize, usize) {
        let max_x = (x + w).min(self.fb.width);
        let max_y = (y + h).min(self.fb.height);
        if x >= max_x || y >= max_y {
            return (0, 0);
        }
        let stride_bytes = self.fb.stride * PIXEL_BYTES;
        let ptr = self.draw_ptr();
        let mut count = 0;
        for cy in y..max_y {
            for cx in x..max_x {
                let offset = cy * stride_bytes + cx * PIXEL_BYTES;
                out[count] = unsafe { core::ptr::read_unaligned(ptr.add(offset) as *const u32) };
                count += 1;
            }
        }
        (max_x - x, max_y - y)
    }

    pub fn restore_rect(&self, x: usize, y: usize, w: usize, h: usize, data: &[u32]) {
        let max_x = (x + w).min(self.fb.width);
        let max_y = (y + h).min(self.fb.height);
        if x >= max_x || y >= max_y {
            return;
        }
        let stride_bytes = self.fb.stride * PIXEL_BYTES;
        let ptr = self.draw_ptr();
        let mut count = 0;
        for cy in y..max_y {
            for cx in x..max_x {
                let offset = cy * stride_bytes + cx * PIXEL_BYTES;
                unsafe {
                    store_pixel(ptr, offset, data[count]);
                }
                count += 1;
            }
        }
    }
}

impl OriginDimensions for KernelDisplay {
    fn size(&self) -> Size {
        Size::new(self.fb.width as u32, self.fb.height as u32)
    }
}

pub struct DirectDisplay {
    fb: FrameBufferConfig,
}

impl DirectDisplay {
    pub const fn new(fb: FrameBufferConfig) -> Self {
        Self { fb }
    }
}

impl OriginDimensions for DirectDisplay {
    fn size(&self) -> Size {
        Size::new(self.fb.width as u32, self.fb.height as u32)
    }
}

impl DrawTarget for DirectDisplay {
    type Color = Rgb888;
    type Error = core::convert::Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        let width = self.fb.width;
        let height = self.fb.height;
        let stride = self.fb.stride;
        let base = self.fb.base;

        for Pixel(coord, color) in pixels.into_iter() {
            if coord.x < 0 || coord.y < 0 {
                continue;
            }
            let x = coord.x as usize;
            let y = coord.y as usize;
            if x >= width || y >= height {
                continue;
            }

            let offset = ((y * stride) + x) * PIXEL_BYTES;
            let word = self.fb.pixel_word(color);
            unsafe {
                store_pixel(base, offset, word);
            }
        }
        Ok(())
    }
}

impl DrawTarget for KernelDisplay {
    type Color = Rgb888;
    type Error = core::convert::Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        let width = self.fb.width;
        let height = self.fb.height;
        let stride = self.fb.stride;
        let base = self.draw_ptr();

        for Pixel(coord, color) in pixels.into_iter() {
            if coord.x < 0 || coord.y < 0 {
                continue;
            }
            let x = coord.x as usize;
            let y = coord.y as usize;
            if x >= width || y >= height {
                continue;
            }

            let offset = ((y * stride) + x) * PIXEL_BYTES;
            let word = self.fb.pixel_word(color);
            unsafe {
                store_pixel(base, offset, word);
            }
        }
        Ok(())
    }
}
