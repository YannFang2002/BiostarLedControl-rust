use crate::RgbColor;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum LedZone {
    RgbHeader,
    Io,
}

impl LedZone {
    pub const ALL: [Self; 2] = [Self::RgbHeader, Self::Io];

    pub const fn id(self) -> &'static str {
        match self {
            Self::RgbHeader => "led-h1",
            Self::Io => "led-io",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::RgbHeader => "RGB 接头 1",
            Self::Io => "I/O 灯区",
        }
    }

    pub const fn enable_mask(self) -> u8 {
        match self {
            Self::RgbHeader => 0x02,
            Self::Io => 0x80,
        }
    }

    pub const fn red(self) -> u8 {
        match self {
            Self::RgbHeader => 0x9C,
            Self::Io => 0xA5,
        }
    }

    pub const fn green(self) -> u8 {
        match self {
            Self::RgbHeader => 0x9D,
            Self::Io => 0xA6,
        }
    }

    pub const fn blue(self) -> u8 {
        match self {
            Self::RgbHeader => 0x9E,
            Self::Io => 0xA7,
        }
    }

    pub const fn mode(self) -> u8 {
        match self {
            Self::RgbHeader => 0x9F,
            Self::Io => 0xA4,
        }
    }

    pub const fn mode_mask(self) -> u8 {
        match self {
            Self::RgbHeader => 0x1F,
            Self::Io => 0x7F,
        }
    }

    pub const fn solid_mode(self) -> u8 {
        match self {
            Self::RgbHeader => 0x01,
            Self::Io => 0x09,
        }
    }

    pub const fn is_solid(self, mode: u8) -> bool {
        (mode & self.mode_mask()) == self.solid_mode()
    }

    pub fn find(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|zone| zone.id().eq_ignore_ascii_case(id))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LedState {
    pub enabled: bool,
    pub mode: u8,
    pub color: RgbColor,
    pub is_solid: bool,
}

impl LedState {
    pub const fn new(enabled: bool, mode: u8, color: RgbColor, is_solid: bool) -> Self {
        Self {
            enabled,
            mode,
            color,
            is_solid,
        }
    }
}
