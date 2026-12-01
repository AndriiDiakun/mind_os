const BOOT_REPORT_BYTES: usize = 3;
pub const BUTTON_MASK: u8 = 0x07;
const MOUSE_SATURATION: i32 = 127;

pub struct MouseBatch {
    pub dx: i32,
    pub dy: i32,
    pub wheel: i32,
    pub buttons: u8,
    pub reports: u32,
    pub saturated: u32,
}

impl MouseBatch {
    pub const fn new() -> Self {
        Self {
            dx: 0,
            dy: 0,
            wheel: 0,
            buttons: 0,
            reports: 0,
            saturated: 0,
        }
    }

    pub fn push_boot_report(&mut self, report: &[u8]) {
        let dx = report[1] as i8 as i32;
        let dy = report[2] as i8 as i32;
        let wheel = if report.len() > BOOT_REPORT_BYTES {
            report[3] as i8 as i32
        } else {
            0
        };
        self.buttons |= report[0] & BUTTON_MASK;
        self.push_motion(dx, dy, wheel);
    }

    pub fn push_motion(&mut self, dx: i32, dy: i32, wheel: i32) {
        self.dx += dx;
        self.dy += dy;
        self.wheel += wheel;
        self.reports += 1;
        if dx.abs() >= MOUSE_SATURATION || dy.abs() >= MOUSE_SATURATION {
            self.saturated += 1;
        }
    }

    pub fn absorb(&mut self, other: MouseBatch) {
        self.dx += other.dx;
        self.dy += other.dy;
        self.wheel += other.wheel;
        self.buttons |= other.buttons;
        self.reports += other.reports;
        self.saturated += other.saturated;
    }
}
