use embedded_graphics::geometry::{OriginDimensions, Size};
use embedded_graphics::pixelcolor::Rgb888;
use embedded_graphics::prelude::*;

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
