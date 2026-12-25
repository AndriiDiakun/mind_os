pub const MAX_REPORTS: usize = 8;
pub const MAX_BUTTONS: usize = 8;
pub const MAX_USAGES: usize = 16;
pub const GLOBAL_DEPTH: usize = 4;
pub const MAX_FIELD_BITS: usize = 4096;
pub const MAX_REPORT_DESCRIPTOR: usize = 8192;

#[derive(Clone, Copy)]
pub struct Hidi2cDescriptor {
    pub version: u16,
    pub report_length: u16,
    pub report_register: u16,
    pub input_register: u16,
    pub max_input: u16,
    pub output_register: u16,
    pub max_output: u16,
    pub command_register: u16,
    pub data_register: u16,
    pub vendor_id: u16,
    pub product_id: u16,
    pub version_id: u16,
}

impl Hidi2cDescriptor {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 30 {
            return None;
        }
        let word = |offset: usize| u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
        if word(0) != 30 {
            return None;
        }
        let descriptor = Self {
            version: word(2),
            report_length: word(4),
            report_register: word(6),
            input_register: word(8),
            max_input: word(10),
            output_register: word(12),
            max_output: word(14),
            command_register: word(16),
            data_register: word(18),
            vendor_id: word(20),
            product_id: word(22),
            version_id: word(24),
        };
        if !(0x0100..0x0200).contains(&descriptor.version) {
            return None;
        }
        if descriptor.report_length == 0
            || descriptor.report_length as usize > MAX_REPORT_DESCRIPTOR
        {
            return None;
        }
        if descriptor.max_input < 3 {
            return None;
        }
        for register in [
            descriptor.report_register,
            descriptor.input_register,
            descriptor.command_register,
            descriptor.data_register,
        ] {
            if register == 0 || register == 0xFFFF {
                return None;
            }
        }
        Some(descriptor)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Field {
    pub offset: u16,
    pub size: u8,
    pub signed: bool,
    pub logical_min: i32,
    pub logical_max: i32,
    pub relative: bool,
}

#[derive(Clone, Copy, Default)]
pub struct ButtonField {
    pub offset: u16,
    pub usage: u8,
}

#[derive(Clone, Copy)]
pub struct ReportLayout {
    pub id: u8,
    pub bits: u16,
    pub x: Option<Field>,
    pub y: Option<Field>,
    pub wheel: Option<Field>,
    pub tip: Option<Field>,
    pub contact_count: Option<Field>,
    pub buttons: [ButtonField; MAX_BUTTONS],
    pub button_count: u8,
}

impl ReportLayout {
    pub const fn new(id: u8) -> Self {
        Self {
            id,
            bits: 0,
            x: None,
            y: None,
            wheel: None,
            tip: None,
            contact_count: None,
            buttons: [ButtonField { offset: 0, usage: 0 }; MAX_BUTTONS],
            button_count: 0,
        }
    }

    pub fn input_bytes(&self) -> usize {
        let header = if self.id != 0 { 1 } else { 0 };
        header + (self.bits as usize + 7) / 8
    }

    pub fn has_motion(&self) -> bool {
        self.x.is_some() && self.y.is_some()
    }

    fn advance(&mut self, bits: u32) {
        let total = self.bits as u32 + bits;
        self.bits = total.min(MAX_FIELD_BITS as u32) as u16;
    }

    fn add_button(&mut self, usage: u8, offset: u16) {
        if self.button_count as usize >= MAX_BUTTONS {
            return;
        }
        if self.buttons[..self.button_count as usize]
            .iter()
            .any(|button| button.usage == usage)
        {
            return;
        }
        self.buttons[self.button_count as usize] = ButtonField { offset, usage };
        self.button_count += 1;
    }
}

#[derive(Clone, Copy)]
pub struct ReportSet {
    layouts: [ReportLayout; MAX_REPORTS],
    count: usize,
    max_input_bytes: usize,
    has_buttons: bool,
}

impl Default for ReportSet {
    fn default() -> Self {
        Self::new()
    }
}

impl ReportSet {
    pub const fn new() -> Self {
        Self {
            layouts: [ReportLayout::new(0); MAX_REPORTS],
            count: 0,
            max_input_bytes: 0,
            has_buttons: false,
        }
    }

    pub fn layouts(&self) -> &[ReportLayout] {
        &self.layouts[..self.count]
    }

    pub fn max_input_bytes(&self) -> usize {
        self.max_input_bytes
    }

    pub fn has_pointer(&self) -> bool {
        self.layouts().iter().any(ReportLayout::has_motion)
    }

    pub fn find(&self, id: u8) -> Option<&ReportLayout> {
        self.layouts().iter().find(|layout| layout.id == id)
    }

    fn ensure(&mut self, id: u8) -> Option<&mut ReportLayout> {
        if let Some(index) = self.layouts[..self.count]
            .iter()
            .position(|layout| layout.id == id)
        {
            return Some(&mut self.layouts[index]);
        }
        if self.count == MAX_REPORTS {
            return None;
        }
        self.layouts[self.count] = ReportLayout::new(id);
        self.count += 1;
        Some(&mut self.layouts[self.count - 1])
    }

    fn add_input(&mut self, globals: &Globals, locals: &Locals, flags: u32) {
        let count = (globals.report_count as usize).min(MAX_FIELD_BITS);
        let size = globals.report_size as usize;
        let Some(layout) = self.ensure(globals.report_id) else {
            return;
        };
        let constant = flags & 0x01 != 0;
        let variable = flags & 0x02 != 0;
        let relative = flags & 0x04 != 0;
        let accepted = count > 0 && size > 0 && size <= 32;
        if accepted && !constant && variable {
            let base = layout.bits as u32;
            for index in 0..count {
                let offset = base.saturating_add((index as u32).saturating_mul(size as u32));
                if offset as usize >= MAX_FIELD_BITS {
                    break;
                }
                let Some(usage) = locals.usage_at(index) else {
                    continue;
                };
                let field = Field {
                    offset: offset as u16,
                    size: size as u8,
                    signed: globals.logical_min < 0,
                    logical_min: globals.logical_min,
                    logical_max: globals.logical_max,
                    relative,
                };
                assign_field(layout, usage, field);
            }
        }
        if accepted {
            layout.advance((count as u32).saturating_mul(size as u32));
        }
    }

    pub fn finish(mut self) -> Self {
        let mut max = 0;
        let mut buttons = false;
        for layout in self.layouts() {
            if layout.has_motion() || layout.button_count > 0 {
                max = max.max(layout.input_bytes());
            }
            buttons |= layout.button_count > 0;
        }
        self.max_input_bytes = max;
        self.has_buttons = buttons;
        self
    }

    pub fn decode(
        &self,
        report: &[u8],
        screen_w: i32,
        screen_h: i32,
        state: &mut PointerState,
    ) -> PointerDelta {
        let mut delta = PointerDelta {
            buttons: state.buttons(),
            ..PointerDelta::default()
        };
        if report.is_empty() || self.count == 0 {
            return delta;
        }
        let uses_ids = self.layouts().iter().any(|layout| layout.id != 0);
        let (id, payload) = if uses_ids {
            (report[0], &report[1..])
        } else {
            (0, report)
        };
        let Some(layout) = self.find(id) else {
            return delta;
        };
        if payload.is_empty() {
            return delta;
        }

        let x = layout.x.and_then(|field| field_value(payload, field));
        let y = layout.y.and_then(|field| field_value(payload, field));
        let before_buttons = state.buttons();
        let wheel = layout
            .wheel
            .and_then(|field| field_value(payload, field))
            .unwrap_or(0);
        let tip = layout.tip.and_then(|field| field_value(payload, field));
        let contact_count = layout
            .contact_count
            .and_then(|field| field_value(payload, field));

        let mut mask = 0u8;
        for button in &layout.buttons[..layout.button_count as usize] {
            let pressed = raw_bits(payload, button.offset as u32, 1).unwrap_or(0) != 0;
            if pressed && (1..=3).contains(&button.usage) {
                mask |= 1 << (button.usage - 1);
            }
        }

        let contact = match tip {
            Some(value) => value != 0,
            None => match contact_count {
                Some(count) => count > 0,
                None => layout.x.is_some(),
            },
        };

        if let (Some(x), Some(y), Some(x_field)) = (x, y, layout.x) {
            if x_field.relative {
                delta.dx = x;
                delta.dy = y;
                delta.moved = true;
            } else if contact {
                let target_x = scale_axis(x, x_field, screen_w);
                let target_y = scale_axis(y, layout.y.unwrap_or(x_field), screen_h);
                if state.have_last {
                    delta.dx = target_x - state.last_x;
                    delta.dy = target_y - state.last_y;
                }
                state.last_x = target_x;
                state.last_y = target_y;
                state.have_last = true;
            } else {
                state.have_last = false;
            }
        }

        if layout.button_count > 0 {
            state.buttons = mask;
        } else if !self.has_buttons {
            if let Some(tip) = tip {
                state.buttons = if tip != 0 { 1 } else { 0 };
            }
        }

        delta.wheel = wheel;
        delta.buttons = state.buttons();
        delta.moved = delta.dx != 0
            || delta.dy != 0
            || wheel != 0
            || state.buttons() != before_buttons;
        delta
    }
}

pub fn parse(descriptor: &[u8]) -> ReportSet {
    let mut set = ReportSet::new();
    let mut globals = Globals::default();
    let mut stack = [Globals::default(); GLOBAL_DEPTH];
    let mut depth = 0usize;
    let mut locals = Locals::default();
    let mut index = 0usize;
    while index < descriptor.len() {
        let prefix = descriptor[index];
        index += 1;
        if prefix == 0xFE {
            if index + 2 > descriptor.len() {
                break;
            }
            let size = descriptor[index] as usize;
            index += 2;
            index = index.saturating_add(size);
            continue;
        }
        let size = match prefix & 0x03 {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 4,
        };
        if index + size > descriptor.len() {
            break;
        }
        let data = &descriptor[index..index + size];
        index += size;
        let kind = (prefix >> 2) & 0x03;
        let tag = prefix >> 4;
        match kind {
            0 => match tag {
                0x8 => {
                    let flags = read_unsigned(data);
                    set.add_input(&globals, &locals, flags);
                    locals = Locals::default();
                }
                _ => locals = Locals::default(),
            },
            1 => match tag {
                0x0 => globals.usage_page = read_unsigned(data) & 0xFFFF,
                0x1 => globals.logical_min = read_signed(data),
                0x2 => {
                    globals.logical_max = if globals.logical_min < 0 {
                        read_signed(data)
                    } else {
                        read_unsigned(data) as i32
                    };
                }
                0x7 => globals.report_size = read_unsigned(data),
                0x8 => globals.report_id = read_unsigned(data) as u8,
                0x9 => globals.report_count = read_unsigned(data),
                0xA => {
                    if depth < GLOBAL_DEPTH {
                        stack[depth] = globals;
                        depth += 1;
                    }
                }
                0xB => {
                    if depth > 0 {
                        depth -= 1;
                        globals = stack[depth];
                    }
                }
                _ => {}
            },
            2 => match tag {
                0x0 => {
                    if locals.count < MAX_USAGES {
                        let usage = full_usage(globals.usage_page, read_unsigned(data), size);
                        locals.usages[locals.count] = usage;
                        locals.count += 1;
                    }
                }
                0x1 => {
                    locals.usage_min =
                        full_usage(globals.usage_page, read_unsigned(data), size);
                    locals.has_range = true;
                }
                0x2 => {
                    locals.usage_max =
                        full_usage(globals.usage_page, read_unsigned(data), size);
                    locals.has_range = true;
                }
                _ => {}
            },
            _ => {}
        }
    }
    set.finish()
}

#[derive(Clone, Copy, Default)]
struct Globals {
    usage_page: u32,
    logical_min: i32,
    logical_max: i32,
    report_size: u32,
    report_count: u32,
    report_id: u8,
}

#[derive(Clone, Copy, Default)]
struct Locals {
    usages: [u32; MAX_USAGES],
    count: usize,
    usage_min: u32,
    usage_max: u32,
    has_range: bool,
}

impl Locals {
    fn usage_at(&self, index: usize) -> Option<u32> {
        if index < self.count {
            return Some(self.usages[index]);
        }
        if self.has_range {
            let usage = self.usage_min.wrapping_add(index as u32);
            if usage <= self.usage_max {
                return Some(usage);
            }
            return None;
        }
        if self.count > 0 {
            return Some(self.usages[self.count - 1]);
        }
        None
    }
}

#[derive(Clone, Copy, Default)]
pub struct PointerState {
    last_x: i32,
    last_y: i32,
    have_last: bool,
    buttons: u8,
}

impl PointerState {
    pub const fn new() -> Self {
        Self {
            last_x: 0,
            last_y: 0,
            have_last: false,
            buttons: 0,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn buttons(&self) -> u8 {
        self.buttons
    }
}

#[derive(Clone, Copy, Default)]
pub struct PointerDelta {
    pub dx: i32,
    pub dy: i32,
    pub wheel: i32,
    pub buttons: u8,
    pub moved: bool,
}

fn assign_field(layout: &mut ReportLayout, usage: u32, field: Field) {
    let page = usage >> 16;
    let id = (usage & 0xFFFF) as u16;
    match (page, id) {
        (0x01, 0x30) | (0x0D, 0x30) => {
            if layout.x.is_none() {
                layout.x = Some(field);
            }
        }
        (0x01, 0x31) | (0x0D, 0x31) => {
            if layout.y.is_none() {
                layout.y = Some(field);
            }
        }
        (0x01, 0x38) => {
            if layout.wheel.is_none() {
                layout.wheel = Some(field);
            }
        }
        (0x09, button) if (1..=MAX_BUTTONS as u16).contains(&button) => {
            layout.add_button(button as u8, field.offset)
        }
        (0x0D, 0x42) => {
            if layout.tip.is_none() {
                layout.tip = Some(field);
            }
        }
        (0x0D, 0x54) => {
            if layout.contact_count.is_none() {
                layout.contact_count = Some(field);
            }
        }
        _ => {}
    }
}

fn full_usage(page: u32, value: u32, size: usize) -> u32 {
    if size == 4 {
        value
    } else {
        (page << 16) | (value & 0xFFFF)
    }
}

fn read_unsigned(data: &[u8]) -> u32 {
    match data.len() {
        0 => 0,
        1 => data[0] as u32,
        2 => u16::from_le_bytes([data[0], data[1]]) as u32,
        _ => u32::from_le_bytes([data[0], data[1], data[2], data[3]]),
    }
}

fn read_signed(data: &[u8]) -> i32 {
    match data.len() {
        0 => 0,
        1 => data[0] as i8 as i32,
        2 => i16::from_le_bytes([data[0], data[1]]) as i32,
        _ => i32::from_le_bytes([data[0], data[1], data[2], data[3]]),
    }
}

fn raw_bits(payload: &[u8], offset: u32, size: u8) -> Option<u32> {
    let size = size as u32;
    if size == 0 || size > 32 {
        return None;
    }
    let end = offset.checked_add(size)?;
    if end as usize > payload.len() * 8 {
        return None;
    }
    let mut value = 0u32;
    for bit in 0..size {
        let position = offset + bit;
        let byte = payload[(position / 8) as usize];
        if byte & (1 << (position % 8)) != 0 {
            value |= 1 << bit;
        }
    }
    Some(value)
}

fn field_value(payload: &[u8], field: Field) -> Option<i32> {
    let raw = raw_bits(payload, field.offset as u32, field.size)?;
    if field.signed {
        let shift = 32 - field.size as u32;
        Some(((raw << shift) as i32) >> shift)
    } else {
        Some(raw as i32)
    }
}

fn scale_axis(value: i32, field: Field, extent: i32) -> i32 {
    let min = field.logical_min as i64;
    let max = field.logical_max as i64;
    if max <= min || extent <= 1 {
        return 0;
    }
    let span = max - min;
    let clamped = (value as i64).clamp(min, max);
    (((clamped - min) * (extent as i64 - 1) + span / 2) / span) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUSE_DESCRIPTOR: &[u8] = &[
        0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29,
        0x03, 0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x05,
        0x81, 0x03, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75,
        0x08, 0x95, 0x03, 0x81, 0x06, 0xC0, 0xC0,
    ];

    const BUTTON_ONLY_DESCRIPTOR: &[u8] = &[
        0x05, 0x09, 0x19, 0x01, 0x29, 0x03, 0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81,
        0x02, 0x95, 0x05, 0x81, 0x03,
    ];

    const TOUCHPAD_DESCRIPTOR: &[u8] = &[
        0x05, 0x0D, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x01, 0x09, 0x22, 0xA1, 0x02, 0x09, 0x42, 0x15,
        0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x01, 0x81, 0x02, 0x95, 0x07, 0x81, 0x03, 0x09, 0x51,
        0x75, 0x08, 0x95, 0x01, 0x81, 0x02, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x16, 0x00, 0x00,
        0x26, 0xFF, 0x0F, 0x75, 0x10, 0x95, 0x02, 0x81, 0x02, 0xC0, 0x05, 0x0D, 0x09, 0x54, 0x15,
        0x00, 0x25, 0x05, 0x75, 0x08, 0x95, 0x01, 0x81, 0x02, 0xC0,
    ];

    fn mouse_report(dx: i8, dy: i8, buttons: u8) -> [u8; 4] {
        [buttons, dx as u8, dy as u8, 0]
    }

    #[test]
    fn rejects_invalid_hidi2c_descriptor() {
        assert!(Hidi2cDescriptor::parse(&[0u8; 30]).is_none());
        let mut bytes = [0u8; 30];
        bytes[0] = 30;
        bytes[2] = 0x00;
        bytes[3] = 0x01;
        bytes[4] = 4;
        bytes[6] = 1;
        bytes[8] = 2;
        bytes[10] = 16;
        bytes[16] = 3;
        bytes[18] = 4;
        assert!(Hidi2cDescriptor::parse(&bytes).is_some());
        bytes[8] = 0;
        assert!(Hidi2cDescriptor::parse(&bytes).is_none());
    }

    #[test]
    fn parses_mouse_descriptor() {
        let set = parse(MOUSE_DESCRIPTOR);
        assert_eq!(set.layouts().len(), 1);
        let layout = &set.layouts()[0];
        assert_eq!(layout.id, 0);
        assert_eq!(layout.button_count, 3);
        assert_eq!(layout.x.unwrap().offset, 8);
        assert_eq!(layout.y.unwrap().offset, 16);
        assert_eq!(layout.wheel.unwrap().offset, 24);
        assert!(layout.x.unwrap().relative);
        assert_eq!(set.max_input_bytes(), 4);
        assert!(set.has_pointer());
    }

    #[test]
    fn decodes_relative_mouse() {
        let set = parse(MOUSE_DESCRIPTOR);
        let mut state = PointerState::new();
        let first = set.decode(&mouse_report(10, -5, 1), 1920, 1080, &mut state);
        assert_eq!((first.dx, first.dy, first.wheel), (10, -5, 0));
        assert_eq!(first.buttons, 1);
        assert!(first.moved);
        let release = set.decode(&mouse_report(0, 0, 0), 1920, 1080, &mut state);
        assert_eq!((release.dx, release.dy), (0, 0));
        assert_eq!(release.buttons, 0);
    }

    #[test]
    fn decodes_mouse_wheel() {
        let set = parse(MOUSE_DESCRIPTOR);
        let mut state = PointerState::new();
        let up = set.decode(&[0, 0, 0, 1], 1920, 1080, &mut state);
        assert_eq!((up.dx, up.dy, up.wheel), (0, 0, 1));
        assert!(up.moved);
        let down = set.decode(&[0, 0, 0, (-1i8) as u8], 1920, 1080, &mut state);
        assert_eq!((down.dx, down.dy, down.wheel), (0, 0, -1));
        assert!(down.moved);
    }

    #[test]
    fn decodes_absolute_touchpad_without_jumps() {
        let set = parse(TOUCHPAD_DESCRIPTOR);
        assert_eq!(set.layouts().len(), 1);
        let layout = &set.layouts()[0];
        assert_eq!(layout.id, 1);
        assert_eq!(set.max_input_bytes(), 8);
        assert!(!layout.x.unwrap().relative);
        assert_eq!(layout.tip.unwrap().offset, 0);
        assert_eq!(layout.contact_count.unwrap().offset, 48);

        let mut state = PointerState::new();
        let first = decode_contact(&set, &mut state, 1024, 2048, 1, 1);
        assert_eq!((first.dx, first.dy), (0, 0));
        assert_eq!(first.buttons, 1);

        let second = decode_contact(&set, &mut state, 2048, 2048, 1, 1);
        assert!(second.dx > 200 && second.dx < 300, "dx {}", second.dx);
        assert_eq!(second.dy, 0);

        let lift = decode_contact(&set, &mut state, 2048, 2048, 0, 0);
        assert_eq!((lift.dx, lift.dy, lift.buttons), (0, 0, 0));

        let retouch = decode_contact(&set, &mut state, 0, 0, 1, 1);
        assert_eq!((retouch.dx, retouch.dy), (0, 0));
        assert_eq!(retouch.buttons, 1);
    }

    #[test]
    fn ignores_unknown_report_ids() {
        let set = parse(TOUCHPAD_DESCRIPTOR);
        let mut state = PointerState::new();
        let delta = set.decode(&[0x02, 1, 0, 0, 0, 0, 0, 0], 1024, 768, &mut state);
        assert!(!delta.moved);
        assert_eq!(delta.buttons, 0);
    }

    #[test]
    fn treats_unsigned_logical_maximum() {
        let descriptor = [
            0x05, 0x01, 0x09, 0x30, 0x15, 0x00, 0x25, 0xFF, 0x75, 0x08, 0x95, 0x01, 0x81, 0x02,
            0x09, 0x31, 0x81, 0x02,
        ];
        let set = parse(&descriptor);
        let layout = &set.layouts()[0];
        assert_eq!(layout.x.unwrap().logical_max, 255);
        assert_eq!(layout.y.unwrap().logical_max, 255);
        let mut state = PointerState::new();
        let first = set.decode(&[0, 0], 255, 255, &mut state);
        assert!(!first.moved);
        let second = set.decode(&[128, 0], 255, 255, &mut state);
        assert!((127..=128).contains(&second.dx), "dx {}", second.dx);
        assert_eq!(second.dy, 0);
    }

    #[test]
    fn counts_button_only_layout_bytes() {
        let set = parse(BUTTON_ONLY_DESCRIPTOR);
        assert_eq!(set.layouts().len(), 1);
        assert_eq!(set.layouts()[0].button_count, 3);
        assert_eq!(set.max_input_bytes(), 1);
        assert!(!set.has_pointer());
    }

    #[test]
    fn tip_switch_overrides_contact_count() {
        let set = parse(TOUCHPAD_DESCRIPTOR);
        let mut state = PointerState::new();
        let pressed = decode_contact(&set, &mut state, 1024, 2048, 1, 1);
        assert_eq!(pressed.buttons, 1);
        let lifted = set.decode(
            &[0x01, 0x00, 0x00, 0x00, 0x08, 0x00, 0x08, 0x01],
            1024,
            768,
            &mut state,
        );
        assert_eq!((lifted.dx, lifted.dy), (0, 0));
        assert_eq!(lifted.buttons, 0);
    }

    #[test]
    fn survives_truncated_descriptors() {
        for length in 0..MOUSE_DESCRIPTOR.len() {
            let set = parse(&MOUSE_DESCRIPTOR[..length]);
            let _ = set.layouts().len();
        }
    }

    fn decode_contact(
        set: &ReportSet,
        state: &mut PointerState,
        x: u16,
        y: u16,
        tip: u8,
        count: u8,
    ) -> PointerDelta {
        let report = [
            0x01,
            tip,
            0x00,
            x as u8,
            (x >> 8) as u8,
            y as u8,
            (y >> 8) as u8,
            count,
        ];
        set.decode(&report, 1024, 768, state)
    }
}
