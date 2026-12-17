use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use embedded_graphics::geometry::{Point, Size};
use embedded_graphics::pixelcolor::Rgb888;
use embedded_graphics::prelude::*;
use embedded_graphics::primitives::{
    Circle, Line, PrimitiveStyleBuilder, Rectangle, RoundedRectangle,
};
use embedded_graphics::text::Text;
use u8g2_fonts::fonts::{u8g2_font_10x20_t_cyrillic, u8g2_font_9x15_t_cyrillic};
use u8g2_fonts::U8g2TextStyle;

use super::chip_layout::{Chip, ChipAction, Hover, Layout, Rect};
use super::theme;
use super::{body_top, prompt_baseline};
use crate::kernel::drivers::block::{BlockDevice, SharedDevice};
use crate::kernel::drivers::cpu::CpuInfo;
use crate::kernel::drivers::display::KernelDisplay;
use crate::kernel::drivers::usb;
use crate::kernel::fs::VfsManager;
use crate::kernel::ui::Metrics;
use crate::kernel::utils::buildinfo;
use crate::kernel::utils::cmos;
use crate::kernel::utils::events;
use crate::kernel::utils::i18n::{plural, tr, Lang, Msg};
use crate::kernel::utils::math::{format_size, format_u32, format_u32_padded, weekday};
use crate::kernel::utils::text::wrap_px;
use crate::kernel::BootInfo;

pub const PROMPT: &str = "mind_kernel> ";

const BOOT_VALUE: &str = "UEFI x86_64";
const EVENT_ROWS: usize = 3;
const STORAGE_ROWS: usize = 4;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MenuKind {
    Drives,
    Lang,
}

#[derive(Clone, Copy)]
pub enum MenuAction {
    Drive(u8),
    Lang(Lang),
}

pub struct MenuItem {
    pub label: String,
    pub action: MenuAction,
    pub active: bool,
}

pub struct Menu {
    pub kind: MenuKind,
    pub chip_index: usize,
    pub items: Vec<MenuItem>,
    pub hover: Option<usize>,
}

pub struct MenuRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub row: i32,
    pub pad: i32,
}

pub fn header_baseline(ui: Metrics) -> i32 {
    ui.scale(38)
}

pub fn separator_y(ui: Metrics) -> i32 {
    ui.scale(66)
}

pub fn header_height(ui: Metrics) -> i32 {
    separator_y(ui) + 2
}

fn chip_specs() -> [(&'static str, ChipAction); 6] {
    [
        (tr(Msg::ChipStart), ChipAction::Command("start")),
        (tr(Msg::ChipDrives), ChipAction::Drives),
        (tr(Msg::ChipLang), ChipAction::Lang),
        (tr(Msg::ChipLog), ChipAction::Command("log")),
        (tr(Msg::ChipHelp), ChipAction::Command("help")),
        (tr(Msg::ChipAbout), ChipAction::Command("about")),
    ]
}

pub fn layout(ui: Metrics, screen_w: i32, screen_h: i32) -> Layout {
    let margin = ui.scale(3).max(2);
    let specs = chip_specs();
    let pad = ui.scale(10);
    let gap = ui.scale(10);
    let height = ui.line_height() + ui.scale(12);
    let widths: Vec<i32> = specs
        .iter()
        .map(|(label, _)| ui.terminal_text_width(label) + pad * 2)
        .collect();
    let total: i32 = widths.iter().sum::<i32>() + gap * (widths.len() as i32 - 1);
    let mut x = (screen_w - total) / 2;
    let y = prompt_baseline(ui, screen_h) - ui.line_height() - ui.scale(8) - height;
    let mut chips = Vec::with_capacity(specs.len());
    for (index, (label, action)) in specs.iter().enumerate() {
        chips.push(Chip {
            label,
            action: *action,
            text_w: widths[index] - pad * 2,
            rect: Rect::new(x, y, widths[index], height),
        });
        x += widths[index] + gap;
    }

    let home_text_w = ui.terminal_text_width(tr(Msg::DashboardChip));
    let home_h = ui.line_height() + ui.scale(10);
    let home_w = home_text_w + ui.scale(16) * 2;
    let baseline = header_baseline(ui);
    let home_x = (screen_w - home_w) / 2;
    let home_y = baseline - home_h / 2 - ui.line_height() / 2 + ui.scale(2);

    Layout {
        chips,
        home: Rect::new(home_x, home_y, home_w, home_h),
        home_text_w,
        margin,
    }
}

pub fn menu_rect(ui: Metrics, screen_w: i32, chip: &Chip, items: &[MenuItem]) -> MenuRect {
    let pad = ui.scale(8);
    let row = ui.line_height() + ui.scale(8);
    let margin = ui.scale(24);
    let mut w = chip.rect.w;
    for item in items {
        w = w.max(ui.terminal_text_width(&item.label) + pad * 2 + ui.scale(10));
    }
    let w = w.min(screen_w - margin * 2).max(ui.scale(80));
    let h = row * items.len() as i32 + pad * 2;
    let x = chip.rect.x.min(screen_w - margin - w).max(margin);
    let y = (chip.rect.y - h - ui.scale(6)).max(header_height(ui) + ui.scale(8));
    MenuRect { x, y, w, h, row, pad }
}

pub fn menu_item_at(rect: &MenuRect, x: i32, y: i32, items: usize) -> Option<usize> {
    if x < rect.x || x >= rect.x + rect.w {
        return None;
    }
    let top = rect.y + rect.pad;
    let bottom = top + rect.row * items as i32;
    if y < top || y >= bottom {
        return None;
    }
    Some(((y - top) / rect.row) as usize)
}

fn paint_corner_frame(display: &mut KernelDisplay, ui: Metrics, screen_w: i32) {
    if !theme::active().hud_frame {
        return;
    }
    let stroke = if ui.large_fonts() { 2 } else { 1 };
    let edge = ui.scale(16).max(10);
    let top = ui.scale(8).max(4);
    let side = ui.scale(58).max(34);
    let span = ui.scale(144).min((screen_w - edge * 2 - ui.scale(48)).max(24));
    let notch = ui.scale(18).min(side / 2);
    let line = |color| {
        PrimitiveStyleBuilder::new()
            .stroke_color(color)
            .stroke_width(stroke)
            .build()
    };
    let fill = |color| PrimitiveStyleBuilder::new().fill_color(color).build();
    let _ = Line::new(Point::new(edge, top), Point::new(edge + span, top))
        .into_styled(line(theme::border()))
        .draw(display);
    let _ = Line::new(Point::new(edge, top), Point::new(edge, top + side))
        .into_styled(line(theme::border()))
        .draw(display);
    let _ = Line::new(Point::new(edge + span, top), Point::new(edge + span + notch, top + notch))
        .into_styled(line(theme::accent_dim()))
        .draw(display);
    let right = screen_w - edge;
    let _ = Line::new(Point::new(right, top), Point::new(right - span, top))
        .into_styled(line(theme::border()))
        .draw(display);
    let _ = Line::new(Point::new(right, top), Point::new(right, top + side))
        .into_styled(line(theme::border()))
        .draw(display);
    let _ = Line::new(Point::new(right - span, top), Point::new(right - span - notch, top + notch))
        .into_styled(line(theme::accent_dim()))
        .draw(display);
    let bar_y = top + ui.scale(12);
    let bar_w = ui.scale(22).max(1) as u32;
    let bar_h = ui.scale(2).max(1) as u32;
    let _ = Rectangle::new(
        Point::new(edge + ui.scale(12), bar_y),
        Size::new(bar_w, bar_h),
    )
    .into_styled(fill(theme::accent_dim()))
    .draw(display);
    let _ = Rectangle::new(
        Point::new(right - ui.scale(12) - bar_w as i32, bar_y),
        Size::new(bar_w, bar_h),
    )
    .into_styled(fill(theme::accent_dim()))
    .draw(display);
}

pub fn paint_header(
    display: &mut KernelDisplay,
    ui: Metrics,
    screen_w: i32,
    hover: Option<Hover>,
    layout: &Layout,
    home_visible: bool,
    ram: Option<&str>,
) {
    let margin = ui.scale(40);
    let baseline = header_baseline(ui);
    let separator = separator_y(ui);
    display.fill_background_rect_i32(0, 0, screen_w, separator + 2);
    paint_corner_frame(display, ui, screen_w);

    let clock = clock_text(cmos::seconds_of_day());
    text(display, ui, &clock, margin, baseline, theme::teal());
    let day = cmos::now()
        .map(|now| tr(weekday_msg(weekday(now.year as u32, now.month as u32, now.day as u32))))
        .unwrap_or("");
    let day_x = margin + ui.terminal_text_width(&clock) + ui.scale(18);
    text(display, ui, day, day_x, baseline, theme::text());

    let title = format!("Mind OS {}", buildinfo::VERSION);
    let title_x = screen_w - margin - ui.terminal_text_width(&title);
    text(display, ui, &title, title_x, baseline, theme::teal());

    if let Some(ram) = ram {
        let ram_x = title_x - ui.scale(24) - ui.terminal_text_width(ram);
        let day_w = ui.terminal_text_width(day);
        if ram_x > day_x + day_w + ui.scale(16) {
            text(display, ui, ram, ram_x, baseline, theme::overlay());
        }
    }

    if !home_visible {
        let line = Rectangle::new(
            Point::new(margin, separator),
            Size::new((screen_w - margin * 2).max(1) as u32, 1),
        );
        let style = PrimitiveStyleBuilder::new().fill_color(theme::border()).build();
        let _ = line.into_styled(style).draw(display);
        return;
    }

    let home = tr(Msg::DashboardChip);
    let home_x = (screen_w - layout.home_text_w) / 2;
    let home_hover = hover == Some(Hover::Home);
    if home_hover {
        let radius = ui.scale(8).clamp(4, 10);
        let shape = RoundedRectangle::with_equal_corners(
            Rectangle::new(
                Point::new(layout.home.x, layout.home.y),
                Size::new(
                    layout.home.w.max(1) as u32,
                    layout.home.h.max(1) as u32,
                ),
            ),
            Size::new(radius as u32, radius as u32),
        );
        let fill = PrimitiveStyleBuilder::new()
            .fill_color(theme::selection())
            .build();
        let _ = shape.into_styled(fill).draw(display);
        let border = PrimitiveStyleBuilder::new()
            .stroke_color(theme::teal())
            .stroke_width(if ui.large_fonts() { 2 } else { 1 })
            .build();
        let _ = shape.into_styled(border).draw(display);
    }
    text(
        display,
        ui,
        home,
        home_x,
        baseline,
        if home_hover { theme::teal() } else { theme::lavender() },
    );
    if !home_hover {
        let underline = Rectangle::new(
            Point::new(home_x, baseline + ui.scale(4)),
            Size::new(layout.home_text_w.max(1) as u32, 1),
        );
        let underline_style = PrimitiveStyleBuilder::new()
            .fill_color(theme::surface2())
            .build();
        let _ = underline.into_styled(underline_style).draw(display);
    }

    let line = Rectangle::new(
        Point::new(margin, separator),
        Size::new((screen_w - margin * 2).max(1) as u32, 1),
    );
    let style = PrimitiveStyleBuilder::new().fill_color(theme::border()).build();
    let _ = line.into_styled(style).draw(display);
}

pub fn paint(
    display: &mut KernelDisplay,
    ui: Metrics,
    screen_w: i32,
    screen_h: i32,
    cpu: &CpuInfo,
    boot: &BootInfo,
    vfs: &VfsManager,
    layout: &Layout,
    menu: Option<&Menu>,
    hover: Option<Hover>,
) {
    let row = ui.line_height() + ui.scale(4);
    let head = ui.line_height() + ui.scale(10);
    let gap_base = ui.scale(14);
    let hint_baseline = layout
        .chips
        .first()
        .map(|chip| chip.rect.y)
        .unwrap_or_else(|| prompt_baseline(ui, screen_h))
        - ui.scale(18);
    let body_bottom = hint_baseline - row;
    let available = body_bottom - body_top(ui);
    let margin = ui.scale(40);
    let icon = ui.scale(22).clamp(12, 26);
    let label_x = margin + icon + ui.scale(14);
    let value_x = margin + ui.scale(250);
    let right_x = screen_w * 54 / 100;
    let value_w = (right_x - value_x - ui.scale(24)).max(ui.scale(40));
    let usb_w = (value_x - label_x - ui.scale(24)).max(ui.scale(40));
    let event_w = (screen_w - margin - value_x).max(ui.scale(40));
    let wrap = |text: &str, max_px: i32| wrap_px(text, max_px, &|ch| ui.terminal_char_w(ch));

    let drives: Vec<alloc::sync::Arc<SharedDevice>> = vfs
        .drives()
        .into_iter()
        .filter(|drive| drive.is_online())
        .collect();
    let usb = usb::dashboard_stats();
    let removable = drives.iter().filter(|drive| drive.is_removable()).count();
    let recent = events::recent(EVENT_ROWS);

    let mut num_buf = [0u8; 10];
    let threads_count = cpu.logical_threads();
    let mut threads = String::from(format_u32(threads_count, &mut num_buf));
    threads.push_str(plural(
        threads_count,
        Msg::ThreadsOne,
        Msg::ThreadsFew,
        Msg::ThreadsMany,
    ));
    let ram = format_size(boot.total_memory_bytes);
    let system_rows = [
        (tr(Msg::LabelCpu), wrap(cpu.brand_str(), value_w), Some(threads)),
        (tr(Msg::LabelRam), wrap(&ram, value_w), None),
        (tr(Msg::LabelBoot), wrap(BOOT_VALUE, value_w), None),
        (tr(Msg::LabelBuild), wrap(buildinfo::short_hash(), value_w), None),
    ];
    let system_row_count: usize = system_rows.iter().map(|(_, lines, _)| lines.len()).sum();

    let controllers = if usb.controllers.is_empty() {
        String::from(tr(Msg::UsbNoControllers))
    } else {
        let mut line = String::new();
        for (index, name) in usb.controllers.iter().enumerate() {
            if index > 0 {
                line.push_str(" + ");
            }
            line.push_str(name);
        }
        if usb.devices > 0 {
            line.push_str("  |  ");
            line.push_str(format_u32(usb.devices as u32, &mut num_buf));
            line.push_str(plural(
                usb.devices as u32,
                Msg::UsbDevicesOne,
                Msg::UsbDevicesFew,
                Msg::UsbDevicesMany,
            ));
        }
        line
    };
    let controller_lines = wrap(&controllers, usb_w);
    let mut kinds: Vec<String> = Vec::new();
    push_kind(&mut kinds, tr(Msg::UsbKeyboard), usb.keyboards);
    push_kind(&mut kinds, tr(Msg::UsbMouse), usb.mice);
    push_kind(&mut kinds, tr(Msg::UsbStorage), removable);
    push_kind(&mut kinds, tr(Msg::UsbHub), usb.hubs);
    let kinds = if kinds.is_empty() {
        String::from(tr(Msg::UsbNone))
    } else {
        kinds.join("  |  ")
    };
    let kind_lines = wrap(&kinds, usb_w);
    let usb_rows = controller_lines.len() + kind_lines.len();

    let model_lines: Vec<Vec<String>> = drives
        .iter()
        .map(|drive| wrap(drive.model(), value_w))
        .collect();
    let event_lines: Vec<Vec<String>> = recent
        .iter()
        .map(|event| wrap(&event.text.resolve(), event_w))
        .collect();

    let mut shown_drives = drives.len().min(STORAGE_ROWS);
    let mut shown_events = recent.len().min(EVENT_ROWS);
    let storage_rows = |shown: usize| {
        if drives.is_empty() {
            1
        } else {
            model_lines.iter().take(shown).map(|lines| lines.len()).sum::<usize>()
                + usize::from(drives.len() > shown)
        }
    };
    let event_rows = |shown: usize| {
        if recent.is_empty() {
            1
        } else {
            event_lines.iter().take(shown).map(|lines| lines.len()).sum()
        }
    };
    let total = |shown_drives: usize, shown_events: usize, gap: i32| {
        head * 4
            + row
                * (system_row_count + storage_rows(shown_drives) + usb_rows + event_rows(shown_events))
                    as i32
            + gap * 3
    };
    while total(shown_drives, shown_events, gap_base) > available
        && (shown_drives > 0 || shown_events > 0)
    {
        if shown_drives > 0 {
            shown_drives -= 1;
        } else {
            shown_events -= 1;
        }
    }
    let spare = (available - total(shown_drives, shown_events, gap_base)).max(0);
    let gap = gap_base + (spare / 3).min(row);

    let mut top = body_top(ui);

    section(display, ui, margin, label_x, top, head, icon, Icon::System, tr(Msg::SectionSystem));
    top += head;
    for (label, lines, right) in &system_rows {
        for (index, line) in lines.iter().enumerate() {
            let baseline = top + index as i32 * row + ui.line_height();
            if index == 0 {
                text(display, ui, label, label_x, baseline, theme::label());
                if let Some(right) = right {
                    text(display, ui, right, right_x, baseline, theme::subtext());
                }
            }
            text(display, ui, line, value_x, baseline, theme::text());
        }
        top += row * lines.len() as i32;
    }
    top += gap;

    section(display, ui, margin, label_x, top, head, icon, Icon::Storage, tr(Msg::SectionStorage));
    top += head;
    let active_id = vfs.current_drive().map(|drive| drive.id());
    if drives.is_empty() {
        text(display, ui, tr(Msg::StorageOffline), label_x, top + ui.line_height(), theme::label());
        top += row;
    } else {
        for (index, drive) in drives.iter().take(shown_drives).enumerate() {
            let lines = &model_lines[index];
            let active = Some(drive.id()) == active_id;
            let letter_color = if active { theme::green() } else { theme::teal() };
            let model_color = if active { theme::green() } else { theme::text() };
            let mut letter = String::new();
            letter.push((b'A' + (drive.id() % 26)) as char);
            letter.push(':');
            let size_text = format_size(drive.size_mb() as u64 * 1024 * 1024);
            for (line_index, line) in lines.iter().enumerate() {
                let baseline = top + line_index as i32 * row + ui.line_height();
                if line_index == 0 {
                    text(display, ui, &letter, label_x, baseline, letter_color);
                    text(display, ui, &size_text, right_x, baseline, theme::subtext());
                }
                text(display, ui, line, value_x, baseline, model_color);
            }
            top += row * lines.len() as i32;
        }
        if drives.len() > shown_drives {
            let baseline = top + ui.line_height();
            let mut more = String::from("+");
            more.push_str(format_u32((drives.len() - shown_drives) as u32, &mut num_buf));
            more.push_str(tr(Msg::StorageMoreSuffix));
            text(display, ui, &more, label_x, baseline, theme::label());
            top += row;
        }
    }
    top += gap;

    section(display, ui, margin, label_x, top, head, icon, Icon::Usb, tr(Msg::SectionUsb));
    top += head;
    for line in &controller_lines {
        text(display, ui, line, label_x, top + ui.line_height(), theme::text());
        top += row;
    }
    for line in &kind_lines {
        text(display, ui, line, label_x, top + ui.line_height(), theme::subtext());
        top += row;
    }
    top += gap;

    section(display, ui, margin, label_x, top, head, icon, Icon::Events, tr(Msg::SectionEvents));
    top += head;
    if recent.is_empty() {
        text(display, ui, tr(Msg::EventsEmpty), label_x, top + ui.line_height(), theme::label());
    } else {
        for (index, event) in recent.iter().take(shown_events).enumerate() {
            let lines = &event_lines[index];
            let color = if event.warn { theme::red() } else { theme::text() };
            for (line_index, line) in lines.iter().enumerate() {
                let baseline = top + line_index as i32 * row + ui.line_height();
                if line_index == 0 {
                    text(display, ui, &clock_text(event.secs), label_x, baseline, theme::label());
                }
                text(display, ui, line, value_x, baseline, color);
            }
            top += row * lines.len() as i32;
        }
    }
    if menu.is_none() {
        let hint = tr(Msg::DashboardHint);
        let hint_x = (screen_w - ui.terminal_text_width(hint)) / 2;
        text(display, ui, hint, hint_x, hint_baseline, theme::label());
    }

    paint_chips(display, ui, layout, menu, hover, None);
    if let Some(menu) = menu {
        paint_menu(display, ui, screen_w, layout, menu);
    }
}

pub fn paint_chips_region(
    display: &mut KernelDisplay,
    ui: Metrics,
    layout: &Layout,
    menu: Option<&Menu>,
    hover: Option<Hover>,
    region: Rect,
) {
    if region.w <= 0 || region.h <= 0 {
        return;
    }
    display.fill_background_rect_i32(region.x, region.y, region.w, region.h);
    paint_chips(display, ui, layout, menu, hover, Some(region));
    display.flush_rect_i32(region.x, region.y, region.w, region.h);
}

fn paint_chips(
    display: &mut KernelDisplay,
    ui: Metrics,
    layout: &Layout,
    menu: Option<&Menu>,
    hover: Option<Hover>,
    clip: Option<Rect>,
) {
    let radius = ui.scale(8).clamp(4, 10);
    let stroke = if ui.large_fonts() { 2 } else { 1 };
    for (index, chip) in layout.chips.iter().enumerate() {
        if clip.map_or(false, |clip| !chip.rect.expand(stroke as i32).intersects(&clip)) {
            continue;
        }
        let open = menu.map_or(false, |menu| menu.chip_index == index);
        let hovered = hover == Some(Hover::Chip(index));
        let rect = Rectangle::new(
            Point::new(chip.rect.x, chip.rect.y),
            Size::new(chip.rect.w.max(1) as u32, chip.rect.h.max(1) as u32),
        );
        let shape = RoundedRectangle::with_equal_corners(
            rect,
            Size::new(radius as u32, radius as u32),
        );
        let fill = PrimitiveStyleBuilder::new()
            .fill_color(if hovered { theme::selection() } else { theme::surface() })
            .build();
        let _ = shape.into_styled(fill).draw(display);
        let border = PrimitiveStyleBuilder::new()
            .stroke_color(if open || hovered { theme::teal() } else { theme::border() })
            .stroke_width(stroke)
            .build();
        let _ = shape.into_styled(border).draw(display);

        let text_x = chip.rect.x + (chip.rect.w - chip.text_w) / 2;
        let baseline =
            chip.rect.y + chip.rect.h / 2 + ui.line_height() / 2 - ui.scale(2);
        text(
            display,
            ui,
            chip.label,
            text_x,
            baseline,
            if open || hovered { theme::teal() } else { theme::text() },
        );
    }
}

fn paint_menu(
    display: &mut KernelDisplay,
    ui: Metrics,
    screen_w: i32,
    layout: &Layout,
    menu: &Menu,
) {
    let Some(chip) = layout.chips.get(menu.chip_index) else {
        return;
    };
    let rect = menu_rect(ui, screen_w, chip, &menu.items);
    let radius = ui.scale(8).clamp(4, 10);
    let stroke = if ui.large_fonts() { 2 } else { 1 };
    let shape = RoundedRectangle::with_equal_corners(
        Rectangle::new(
            Point::new(rect.x, rect.y),
            Size::new(rect.w.max(1) as u32, rect.h.max(1) as u32),
        ),
        Size::new(radius as u32, radius as u32),
    );
    let fill = PrimitiveStyleBuilder::new().fill_color(theme::surface()).build();
    let _ = shape.into_styled(fill).draw(display);
    let border = PrimitiveStyleBuilder::new()
        .stroke_color(theme::border())
        .stroke_width(stroke)
        .build();
    let _ = shape.into_styled(border).draw(display);

    for index in 0..menu.items.len() {
        paint_menu_item(display, ui, &rect, menu, index);
    }
}

pub fn menu_row_rect(ui: Metrics, rect: &MenuRect, index: usize) -> Rect {
    let inset = if ui.large_fonts() { 2 } else { 1 };
    let row_top = rect.y + rect.pad + index as i32 * rect.row;
    Rect::new(rect.x + inset, row_top, (rect.w - inset * 2).max(1), rect.row)
}

pub fn paint_menu_rows(
    display: &mut KernelDisplay,
    ui: Metrics,
    screen_w: i32,
    layout: &Layout,
    menu: &Menu,
    region: Rect,
) {
    let Some(chip) = layout.chips.get(menu.chip_index) else {
        return;
    };
    let rect = menu_rect(ui, screen_w, chip, &menu.items);
    for index in 0..menu.items.len() {
        if menu_row_rect(ui, &rect, index).intersects(&region) {
            paint_menu_item(display, ui, &rect, menu, index);
        }
    }
}

fn paint_menu_item(
    display: &mut KernelDisplay,
    ui: Metrics,
    rect: &MenuRect,
    menu: &Menu,
    index: usize,
) {
    let Some(item) = menu.items.get(index) else {
        return;
    };
    let row = menu_row_rect(ui, rect, index);
    let fill = if menu.hover == Some(index) {
        theme::selection()
    } else {
        theme::surface()
    };
    display.fill_rect_i32(row.x, row.y, row.w, row.h, fill);
    let baseline = row.y + row.h / 2 + ui.line_height() / 2 - ui.scale(2);
    let color = if item.active { theme::green() } else { theme::text() };
    let max_px = (rect.w - rect.pad * 3).max(ui.scale(20));
    text(
        display,
        ui,
        &fit_text(ui, &item.label, max_px),
        rect.x + rect.pad,
        baseline,
        color,
    );
    if item.active {
        let dot = ui.scale(3).clamp(2, 4);
        let dot_x = rect.x + rect.w - rect.pad - dot;
        let dot_y = row.y + (row.h - dot) / 2;
        let style = PrimitiveStyleBuilder::new().fill_color(theme::green()).build();
        let _ = Circle::new(Point::new(dot_x, dot_y), dot as u32)
            .into_styled(style)
            .draw(display);
    }
}

fn push_kind(kinds: &mut Vec<String>, name: &str, count: usize) {
    if count == 0 {
        return;
    }
    let mut entry = String::from(name);
    if count > 1 {
        entry.push_str(" x");
        entry.push_str(format_u32(count as u32, &mut [0u8; 10]));
    }
    kinds.push(entry);
}

fn text(display: &mut KernelDisplay, ui: Metrics, value: &str, x: i32, baseline: i32, color: Rgb888) {
    let style = if ui.large_fonts() {
        U8g2TextStyle::new(u8g2_font_10x20_t_cyrillic, color)
    } else {
        U8g2TextStyle::new(u8g2_font_9x15_t_cyrillic, color)
    };
    let _ = Text::new(value, Point::new(x, baseline), style).draw(display);
}

fn fit_text(ui: Metrics, value: &str, max_px: i32) -> String {
    if ui.terminal_text_width(value) <= max_px {
        return String::from(value);
    }
    let ellipsis = "...";
    let reserve = ui.terminal_text_width(ellipsis);
    let mut out = String::new();
    for ch in value.chars() {
        out.push(ch);
        if ui.terminal_text_width(&out) + reserve > max_px {
            out.pop();
            break;
        }
    }
    let len = out.trim_end().len();
    out.truncate(len);
    out.push_str(ellipsis);
    out
}

fn clock_text(secs: u32) -> String {
    let mut buf = [0u8; 10];
    let mut out = String::new();
    out.push_str(format_u32_padded(secs / 3600, &mut buf));
    out.push(':');
    out.push_str(format_u32_padded((secs / 60) % 60, &mut buf));
    out
}

fn weekday_msg(index: u8) -> Msg {
    match index {
        1 => Msg::WeekdayMon,
        2 => Msg::WeekdayTue,
        3 => Msg::WeekdayWed,
        4 => Msg::WeekdayThu,
        5 => Msg::WeekdayFri,
        6 => Msg::WeekdaySat,
        _ => Msg::WeekdaySun,
    }
}

#[derive(Clone, Copy)]
enum Icon {
    System,
    Storage,
    Usb,
    Events,
}

fn section(
    display: &mut KernelDisplay,
    ui: Metrics,
    margin: i32,
    label_x: i32,
    top: i32,
    head: i32,
    icon: i32,
    kind: Icon,
    title: &str,
) {
    let icon_top = top + (head - icon) / 2;
    paint_icon(display, kind, margin, icon_top, icon);
    text(display, ui, title, label_x, top + ui.line_height(), theme::teal());
}

fn paint_icon(display: &mut KernelDisplay, kind: Icon, x: i32, y: i32, size: i32) {
    let stroke = if size >= 18 { 2 } else { 1 };
    let color = theme::teal();
    let style = PrimitiveStyleBuilder::new()
        .stroke_color(color)
        .stroke_width(stroke)
        .build();
    match kind {
        Icon::System => {
            let outer = RoundedRectangle::with_equal_corners(
                Rectangle::new(Point::new(x, y), Size::new(size as u32, size as u32)),
                Size::new(3, 3),
            );
            let _ = outer.into_styled(style).draw(display);
            let inner = size / 3;
            let inner_rect = Rectangle::new(
                Point::new(x + (size - inner) / 2, y + (size - inner) / 2),
                Size::new(inner.max(2) as u32, inner.max(2) as u32),
            );
            let _ = inner_rect.into_styled(style).draw(display);
        }
        Icon::Storage => {
            let bay = (size / 3).max(3);
            for index in 0..3 {
                let bay_y = y + index * bay;
                let rect = RoundedRectangle::with_equal_corners(
                    Rectangle::new(
                        Point::new(x, bay_y),
                        Size::new(size as u32, (bay - 2).max(2) as u32),
                    ),
                    Size::new(2, 2),
                );
                let _ = rect.into_styled(style).draw(display);
            }
        }
        Icon::Usb => {
            let cx = x + size / 2;
            let _ = Line::new(Point::new(cx, y + size), Point::new(cx, y + size / 6))
                .into_styled(style)
                .draw(display);
            let _ = Line::new(
                Point::new(cx, y + size / 6),
                Point::new(cx - size / 4, y + size / 3),
            )
            .into_styled(style)
            .draw(display);
            let _ = Line::new(
                Point::new(cx, y + size / 6),
                Point::new(cx + size / 4, y + size / 3),
            )
            .into_styled(style)
            .draw(display);
            let branch = size / 3;
            let _ = Line::new(
                Point::new(cx, y + size / 2),
                Point::new(cx - branch, y + size / 2 - branch / 2),
            )
            .into_styled(style)
            .draw(display);
            let _ = Line::new(
                Point::new(cx, y + size * 2 / 3),
                Point::new(cx + branch, y + size * 2 / 3 - branch / 2),
            )
            .into_styled(style)
            .draw(display);
            let dot = PrimitiveStyleBuilder::new().fill_color(color).build();
            let _ = Circle::new(
                Point::new(cx - branch - 1, y + size / 2 - branch / 2 - 1),
                3,
            )
            .into_styled(dot)
            .draw(display);
        }
        Icon::Events => {
            let rect = RoundedRectangle::with_equal_corners(
                Rectangle::new(Point::new(x, y), Size::new(size as u32, size as u32)),
                Size::new(2, 2),
            );
            let _ = rect.into_styled(style).draw(display);
            let _ = Line::new(
                Point::new(x, y + size / 3),
                Point::new(x + size, y + size / 3),
            )
            .into_styled(style)
            .draw(display);
            let dot = PrimitiveStyleBuilder::new().fill_color(color).build();
            for dx in [size / 3, size * 2 / 3] {
                let _ = Rectangle::new(Point::new(x + dx, y + size * 2 / 3), Size::new(2, 2))
                    .into_styled(dot)
                    .draw(display);
            }
        }
    }
}
