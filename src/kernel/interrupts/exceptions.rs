use core::fmt::Write;
use embedded_graphics::mono_font::ascii::FONT_9X15;
use embedded_graphics::mono_font::MonoTextStyle;
use embedded_graphics::pixelcolor::Rgb888;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::{PrimitiveStyleBuilder, Rectangle};
use embedded_graphics::text::Text;
use x86_64::registers::control::Cr2;
use x86_64::structures::idt::{InterruptStackFrame, PageFaultErrorCode};

use crate::kernel::drivers::display::{DirectDisplay, FrameBufferConfig};
use crate::kernel::memory::paging::kpti;
use crate::kernel::user::fault;
use crate::kernel::utils::{bootlog, buildinfo, serial};
use crate::kernel::utils::sync::SpinMutex;
use crate::kernel::utils::text::StackText;

pub const EXC_DIVIDE_ERROR: &str = "#DE Divide Error";
pub const EXC_NMI: &str = "#NMI Non-Maskable Interrupt";
pub const EXC_HV_INJECTION: &str = "#HV Hypervisor Injection Exception";
pub const EXC_CP_PROTECTION: &str = "#CP Control Protection Exception";
pub const EXC_VMM_COMMUNICATION: &str = "#VC VMM Communication Exception";
pub const EXC_OVERFLOW: &str = "#OF Overflow";
pub const EXC_BOUND_RANGE: &str = "#BR Bound Range Exceeded";
pub const EXC_INVALID_OPCODE: &str = "#UD Invalid Opcode";
pub const EXC_DEVICE_NOT_AVAILABLE: &str = "#NM Device Not Available";
pub const EXC_X87_FPE: &str = "#MF x87 Floating-Point Error";
pub const EXC_MACHINE_CHECK: &str = "#MC Machine Check";
pub const EXC_SIMD_FPE: &str = "#XM SIMD Floating-Point Exception";
pub const EXC_VIRTUALIZATION: &str = "#VE Virtualization Exception";
pub const EXC_INVALID_TSS: &str = "#TS Invalid TSS";
pub const EXC_SEGMENT_NOT_PRESENT: &str = "#NP Segment Not Present";
pub const EXC_STACK_SEGMENT_FAULT: &str = "#SS Stack Segment Fault";
pub const EXC_GPF: &str = "#GP General Protection Fault";
pub const EXC_ALIGNMENT_CHECK: &str = "#AC Alignment Check";
pub const EXC_SECURITY_EXCEPTION: &str = "#SX Security Exception";
pub const EXC_PAGE_FAULT: &str = "#PF Page Fault";
pub const EXC_DOUBLE_FAULT: &str = "#DF Double Fault";

const BG: Rgb888 = Rgb888::new(17, 17, 27);
const PANEL: Rgb888 = Rgb888::new(30, 31, 34);
const HEADER_BG: Rgb888 = Rgb888::new(235, 60, 80);
const TEXT: Rgb888 = Rgb888::new(205, 214, 244);
const DIM: Rgb888 = Rgb888::new(166, 173, 200);

const CHAR_W: i32 = 9;
const ROW_H: i32 = 18;

struct FbHolder(FrameBufferConfig);

unsafe impl Send for FbHolder {}

static FRAMEBUFFER: SpinMutex<Option<FbHolder>> = SpinMutex::new(None);

pub fn set_framebuffer(fb: FrameBufferConfig) {
    *FRAMEBUFFER.lock() = Some(FbHolder(fb));
}

pub(crate) fn framebuffer_present() -> bool {
    match FRAMEBUFFER.try_lock() {
        Some(guard) => guard.is_some(),
        None => false,
    }
}

fn split_line(text: &str, max_chars: usize) -> (&str, &str) {
    let limit = max_chars.max(1);
    let mut chars = 0usize;
    let mut limit_end = None;
    let mut soft_end = None;
    for (index, ch) in text.char_indices() {
        if chars == limit {
            limit_end = Some(index);
            break;
        }
        if ch == ' ' && index > 0 {
            soft_end = Some(index);
        }
        chars += 1;
    }
    let Some(limit_end) = limit_end else {
        return (text, "");
    };
    let split = match soft_end {
        Some(position) if position * 2 >= limit_end => position,
        _ => limit_end,
    };
    (&text[..split], text[split..].trim_start())
}

fn draw_wrapped(
    display: &mut DirectDisplay,
    text: &str,
    x: i32,
    top: i32,
    max_chars: usize,
    max_lines: usize,
    style: MonoTextStyle<Rgb888>,
) -> i32 {
    let mut y = top;
    let mut rest = text;
    let mut drawn = 0usize;
    while !rest.is_empty() && drawn < max_lines {
        let (head, tail) = split_line(rest, max_chars);
        let _ = Text::new(head, Point::new(x, y), style).draw(display);
        rest = tail;
        y += ROW_H;
        drawn += 1;
    }
    y
}

fn draw_build_stamp(display: &mut DirectDisplay, fb: FrameBufferConfig, left: i32) {
    let style = MonoTextStyle::new(&FONT_9X15, DIM);
    let y = fb.height as i32 - 24;
    let _ = Text::new("build ", Point::new(left, y), style).draw(display);
    let _ = Text::new(buildinfo::STAMP, Point::new(left + 54, y), style).draw(display);
}

fn draw_boot_tail(display: &mut DirectDisplay, fb: FrameBufferConfig, top: i32, left: i32, max_chars: usize) {
    let bottom = fb.height as i32 - 40;
    let rows = (bottom - top) / ROW_H - 1;
    if rows < 1 {
        return;
    }
    let label_style = MonoTextStyle::new(&FONT_9X15, DIM);
    let body_style = MonoTextStyle::new(&FONT_9X15, TEXT);
    let _ = Text::new("Last boot log:", Point::new(left, top), label_style).draw(display);
    let mut y = top + ROW_H;
    bootlog::tail(rows as usize, |line| {
        let (head, _) = split_line(line, max_chars);
        let _ = Text::new(head, Point::new(left, y), body_style).draw(display);
        y += ROW_H;
    });
}

pub(crate) fn panic_screen(
    message: Option<&str>,
    detail: Option<&str>,
    file: &str,
    line: u32,
) {
    let fb = match FRAMEBUFFER.try_lock() {
        Some(guard) => match guard.as_ref() {
            Some(holder) => holder.0,
            None => return,
        },
        None => return,
    };
    let mut display = DirectDisplay::new(fb);

    let _ = Rectangle::new(Point::new(0, 0), Size::new(fb.width as u32, fb.height as u32))
        .into_styled(PrimitiveStyleBuilder::new().fill_color(BG).build())
        .draw(&mut display);

    let panel_x = 60i32;
    let panel_y = 60i32;
    let panel_w = (fb.width as i32 - 120).max(0);
    let panel_h = (128 + 7 * 24).min((fb.height as i32 - 120).max(0));
    if panel_w < 200 || panel_h < 120 {
        draw_build_stamp(&mut display, fb, 8);
        return;
    }

    let _ = Rectangle::new(Point::new(panel_x, panel_y), Size::new(panel_w as u32, panel_h as u32))
        .into_styled(PrimitiveStyleBuilder::new().fill_color(PANEL).build())
        .draw(&mut display);
    let _ = Rectangle::new(Point::new(panel_x, panel_y), Size::new(panel_w as u32, 40))
        .into_styled(PrimitiveStyleBuilder::new().fill_color(HEADER_BG).build())
        .draw(&mut display);

    let header_style = MonoTextStyle::new(&FONT_9X15, BG);
    let body_style = MonoTextStyle::new(&FONT_9X15, TEXT);
    let dim_style = MonoTextStyle::new(&FONT_9X15, DIM);

    let _ = Text::new(
        "MIND OS :: KERNEL PANIC",
        Point::new(panel_x + 16, panel_y + 27),
        header_style,
    )
    .draw(&mut display);

    let text_left = panel_x + 20;
    let max_chars = ((panel_w - 40) / CHAR_W).max(8) as usize;

    let message_style = if message.is_some() { body_style } else { dim_style };
    let message_text = message.unwrap_or("explicit panic (no message)");
    let mut y = draw_wrapped(&mut display, message_text, text_left, panel_y + 72, max_chars, 3, message_style);

    y += 6;
    let _ = Text::new("at ", Point::new(text_left, y), dim_style).draw(&mut display);
    let (file_head, _) = split_line(file, max_chars.saturating_sub(4));
    let file_x = text_left + 27;
    let _ = Text::new(file_head, Point::new(file_x, y), dim_style).draw(&mut display);
    let line_x = file_x + (file_head.chars().count() as i32) * CHAR_W;
    let mut line_buf = [0u8; 10];
    let num_text = crate::kernel::utils::math::format_u32(line, &mut line_buf);
    let _ = Text::new(":", Point::new(line_x, y), dim_style).draw(&mut display);
    let _ = Text::new(&num_text, Point::new(line_x + CHAR_W, y), dim_style).draw(&mut display);

    y += 24;
    if let Some(detail) = detail {
        y = draw_wrapped(
            &mut display,
            detail,
            text_left,
            y,
            max_chars,
            4,
            dim_style,
        );
    }
    y += 6;
    let _ = Text::new(
        "System halted. Reset the machine to continue.",
        Point::new(text_left, y),
        body_style,
    )
    .draw(&mut display);

    draw_build_stamp(&mut display, fb, panel_x);
    draw_boot_tail(&mut display, fb, panel_y + panel_h + 24, text_left, max_chars);
}

pub(crate) extern "x86-interrupt" fn breakpoint_handler(_frame: InterruptStackFrame) {
    let from_user = kpti::enter_from();
    bootlog::log("IDT: breakpoint (#BP) handled, execution resumed\n");
    kpti::leave_to(from_user);
}

pub(crate) extern "x86-interrupt" fn debug_handler(_frame: InterruptStackFrame) {
    let from_user = kpti::enter_from();
    bootlog::log("IDT: debug (#DB) event, execution resumed\n");
    kpti::leave_to(from_user);
}

pub(crate) extern "x86-interrupt" fn page_fault_handler(
    frame: InterruptStackFrame,
    code: PageFaultErrorCode,
) {
    let _ = kpti::enter_from();
    trap(
        frame,
        fault::KIND_PAGE_FAULT,
        Some(code.bits()),
        Cr2::read().as_u64(),
    )
}

pub(crate) extern "x86-interrupt" fn double_fault_handler(frame: InterruptStackFrame, code: u64) -> ! {
    let _ = kpti::enter_from();
    fatal(frame, EXC_DOUBLE_FAULT, Some(code))
}

fn is_user_frame(frame: &InterruptStackFrame) -> bool {
    frame.code_segment & 3 == 3
}

pub(crate) fn trap(
    frame: InterruptStackFrame,
    kind: u64,
    code: Option<u64>,
    address: u64,
) -> ! {
    if is_user_frame(&frame) {
        fault::terminate(
            kind,
            code.unwrap_or(0),
            frame.instruction_pointer.as_u64(),
            address,
        );
    }
    fatal(frame, fault::name(kind), code)
}

pub(crate) fn fatal(frame: InterruptStackFrame, name: &'static str, code: Option<u64>) -> ! {
    let mut buffer = [0u8; 512];
    let report = dump_report(&mut buffer, &frame, name, code);
    serial::write_str("IDT: unhandled CPU exception: ");
    serial::write_str(name);
    serial::write_str("\n");
    serial::write_str(report);

    if framebuffer_present() {
        render_fault_screen(report);
    }

    halt_forever();
}

fn dump_report<'a>(
    buffer: &'a mut [u8],
    frame: &InterruptStackFrame,
    name: &'static str,
    code: Option<u64>,
) -> &'a str {
    let mut text = StackText::new(buffer);
    let _ = writeln!(text, "Exception : {}", name);
    if let Some(value) = code {
        let _ = writeln!(text, "Error code: {:#018x}", value);
    }
    let _ = writeln!(text, "RIP   = {:#018x}", frame.instruction_pointer.as_u64());
    let _ = writeln!(
        text,
        "CS    = {:#06x}   SS = {:#06x}",
        frame.code_segment, frame.stack_segment
    );
    let _ = writeln!(text, "RFLAGS= {:#018x}", frame.cpu_flags);
    let _ = writeln!(text, "RSP   = {:#018x}", frame.stack_pointer.as_u64());
    let _ = write!(text, "Kernel halted. Reset the machine to continue.");
    text.finish()
}

fn render_fault_screen(report: &str) {
    let fb = match FRAMEBUFFER.try_lock() {
        Some(guard) => match guard.as_ref() {
            Some(holder) => holder.0,
            None => return,
        },
        None => return,
    };
    let mut display = DirectDisplay::new(fb);
    let _ = Rectangle::new(Point::new(0, 0), Size::new(fb.width as u32, fb.height as u32))
        .into_styled(PrimitiveStyleBuilder::new().fill_color(BG).build())
        .draw(&mut display);

    let title_style = MonoTextStyle::new(&FONT_9X15, TEXT);
    let header_style = MonoTextStyle::new(&FONT_9X15, BG);
    let body_style = MonoTextStyle::new(&FONT_9X15, TEXT);
    let footer_style = MonoTextStyle::new(&FONT_9X15, DIM);

    let margin = 60i32;
    let panel_x = margin;
    let panel_y = margin;
    let panel_w = (fb.width as i32 - margin * 2).max(0);
    let rows = report.lines().count();
    let panel_h = (96 + rows as i32 * 24 + 40).min((fb.height as i32 - margin * 2).max(0));
    if panel_w < 200 || panel_h < 120 {
        draw_build_stamp(&mut display, fb, 8);
        return;
    }

    let _ = Rectangle::new(Point::new(panel_x, panel_y), Size::new(panel_w as u32, panel_h as u32))
        .into_styled(PrimitiveStyleBuilder::new().fill_color(PANEL).build())
        .draw(&mut display);
    let _ = Rectangle::new(Point::new(panel_x, panel_y), Size::new(panel_w as u32, 40))
        .into_styled(PrimitiveStyleBuilder::new().fill_color(HEADER_BG).build())
        .draw(&mut display);

    let _ = Text::new(
        "MIND OS :: UNHANDLED CPU EXCEPTION",
        Point::new(panel_x + 16, panel_y + 27),
        header_style,
    )
    .draw(&mut display);

    let mut y = panel_y + 72;
    let count = rows;
    for (i, line) in report.lines().enumerate() {
        let style = if i + 1 == count { footer_style } else { body_style };
        let _ = Text::new(line, Point::new(panel_x + 20, y), style).draw(&mut display);
        y += 24;
    }

    let title = "Kernel fault diagnostics :: IDT active";
    let footer_y = fb.height as i32 - 24;
    let _ = Text::new(title, Point::new(panel_x + 16, footer_y), title_style).draw(&mut display);
    let stamp_x = panel_x + 16 + (title.chars().count() as i32) * CHAR_W + 24;
    let _ = Text::new("build ", Point::new(stamp_x, footer_y), footer_style).draw(&mut display);
    let _ = Text::new(buildinfo::STAMP, Point::new(stamp_x + 54, footer_y), footer_style).draw(&mut display);

    let max_chars = ((panel_w - 40) / CHAR_W).max(8) as usize;
    draw_boot_tail(&mut display, fb, panel_y + panel_h + 24, panel_x + 20, max_chars);
}

pub(crate) fn halt_forever() -> ! {
    loop {
        unsafe {
            core::arch::asm!("cli", "hlt", options(nomem, nostack, preserves_flags));
        }
    }
}
