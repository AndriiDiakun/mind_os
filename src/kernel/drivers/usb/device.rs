pub const MAX_ROUTE_DEPTH: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceSpeed {
    Low,
    Full,
    High,
    Super,
}

impl DeviceSpeed {
    pub fn name(self) -> &'static str {
        match self {
            DeviceSpeed::Low => "low",
            DeviceSpeed::Full => "full",
            DeviceSpeed::High => "high",
            DeviceSpeed::Super => "super",
        }
    }

    pub fn initial_packet_size(self) -> u16 {
        match self {
            DeviceSpeed::Low | DeviceSpeed::Full => 8,
            DeviceSpeed::High => 64,
            DeviceSpeed::Super => 512,
        }
    }

    pub fn endpoint_zero_packet(self, descriptor: u8) -> u16 {
        match self {
            DeviceSpeed::Low => 8,
            DeviceSpeed::Full => {
                let reported = descriptor as u16;
                if matches!(reported, 8 | 16 | 32 | 64) {
                    reported
                } else {
                    64
                }
            }
            DeviceSpeed::High => 64,
            DeviceSpeed::Super => 512,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct RoutePath {
    ports: [u8; MAX_ROUTE_DEPTH],
    depth: u8,
}

impl RoutePath {
    pub const EMPTY: Self = Self {
        ports: [0; MAX_ROUTE_DEPTH],
        depth: 0,
    };

    pub fn child(self, port: u8) -> Self {
        let mut next = self;
        let depth = next.depth as usize;
        if depth < MAX_ROUTE_DEPTH {
            next.ports[depth] = port & 0x0f;
            next.depth += 1;
        }
        next
    }

    pub fn encode(self) -> u32 {
        let mut value = 0;
        for index in 0..self.depth as usize {
            value |= (self.ports[index] as u32) << (4 * index);
        }
        value
    }

    pub fn is_empty(self) -> bool {
        self.depth == 0
    }

    pub fn is_prefix_of(self, other: Self) -> bool {
        if self.depth > other.depth {
            return false;
        }
        (0..self.depth as usize).all(|index| self.ports[index] == other.ports[index])
    }

    pub fn segments(self) -> impl Iterator<Item = u8> {
        (0..self.depth as usize).map(move |index| self.ports[index])
    }
}

#[derive(Clone, Copy)]
pub struct TtRoute {
    pub hub_address: u8,
    pub port: u8,
}

#[derive(Clone, Copy)]
pub struct HubRoute {
    pub hub_address: u8,
    pub hub_port: u8,
    pub tt: Option<TtRoute>,
    pub path: RoutePath,
}

impl HubRoute {
    pub fn needs_split(self, device_speed: DeviceSpeed) -> bool {
        self.tt.is_some() && device_speed != DeviceSpeed::High
    }
}

#[derive(Clone, Copy)]
pub struct DevicePlacement {
    pub speed: DeviceSpeed,
    pub route: Option<HubRoute>,
    pub root_port: u8,
}

#[derive(Clone, Copy)]
pub struct UsbDevice {
    pub address: u8,
    pub speed: DeviceSpeed,
    pub vendor_id: u16,
    pub product_id: u16,
    pub device_class: u8,
    pub max_packet_size0: u16,
    pub config_value: u8,
    pub num_interfaces: u8,
    pub route: Option<HubRoute>,
    pub root_port: u8,
}

impl UsbDevice {
    pub fn path(&self) -> RoutePath {
        self.route.map_or(RoutePath::EMPTY, |route| route.path)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DeviceKey {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
    pub root_port: u8,
    pub path: u32,
}

impl DeviceKey {
    pub fn new(location: (u8, u8, u8), device: &UsbDevice) -> Self {
        Self {
            bus: location.0,
            device: location.1,
            function: location.2,
            root_port: device.root_port,
            path: device.path().encode(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct UsbTarget {
    pub address: u8,
    pub speed: DeviceSpeed,
    pub max_packet: u16,
    pub route: Option<HubRoute>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PipeKind {
    Interrupt,
    Bulk,
}

#[derive(Clone, Copy)]
pub struct Pipe {
    pub target: UsbTarget,
    pub endpoint: u8,
    pub max_packet: u16,
    pub interval: u8,
    pub kind: PipeKind,
    pub toggle: bool,
    pub active: bool,
}

pub const MAX_PIPES: usize = 8;

impl UsbTarget {
    pub fn new(address: u8, speed: DeviceSpeed, max_packet: u16, route: Option<HubRoute>) -> Self {
        Self {
            address,
            speed,
            max_packet,
            route,
        }
    }

    pub fn of(device: &UsbDevice) -> Self {
        Self::new(
            device.address,
            device.speed,
            device.max_packet_size0,
            device.route,
        )
    }
}
