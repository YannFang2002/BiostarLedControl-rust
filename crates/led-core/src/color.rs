use std::fmt;

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct RgbColor {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl RgbColor {
    pub const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }

    pub fn parse(hex: &str) -> Option<Self> {
        if hex.len() != 6 || !hex.bytes().all(|value| value.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(hex, 16).ok()?;
        Some(Self {
            red: ((value >> 16) & 0xFF) as u8,
            green: ((value >> 8) & 0xFF) as u8,
            blue: (value & 0xFF) as u8,
        })
    }

    pub fn from_hsv(hue: f64, saturation: f64, brightness: f64) -> Self {
        let chroma = brightness * saturation;
        let secondary = chroma * (1.0 - ((hue / 60.0) % 2.0 - 1.0).abs());
        let (red, green, blue) = if hue < 60.0 {
            (chroma, secondary, 0.0)
        } else if hue < 120.0 {
            (secondary, chroma, 0.0)
        } else if hue < 180.0 {
            (0.0, chroma, secondary)
        } else if hue < 240.0 {
            (0.0, secondary, chroma)
        } else if hue < 300.0 {
            (secondary, 0.0, chroma)
        } else {
            (chroma, 0.0, secondary)
        };
        let offset = brightness - chroma;
        Self {
            red: round_byte((red + offset) * 255.0),
            green: round_byte((green + offset) * 255.0),
            blue: round_byte((blue + offset) * 255.0),
        }
    }

    pub const fn channels(self) -> [u8; 3] {
        [self.red, self.green, self.blue]
    }

    pub fn to_hex(self) -> String {
        format!("{:02X}{:02X}{:02X}", self.red, self.green, self.blue)
    }
}

impl fmt::Display for RgbColor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{:02X}{:02X}{:02X}",
            self.red, self.green, self.blue
        )
    }
}

pub(crate) fn round_byte(value: f64) -> u8 {
    value.round_ties_even().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::RgbColor;

    #[test]
    fn parses_and_formats_hex() {
        let color = RgbColor::parse("ad91ff").expect("valid color");
        assert_eq!(color, RgbColor::new(173, 145, 255));
        assert_eq!(color.to_hex(), "AD91FF");
        assert!(RgbColor::parse("AD91F").is_none());
        assert!(RgbColor::parse("GG0000").is_none());
    }

    #[test]
    fn hsv_matches_reference_red_green_blue() {
        assert_eq!(RgbColor::from_hsv(0.0, 1.0, 1.0), RgbColor::new(255, 0, 0));
        assert_eq!(
            RgbColor::from_hsv(120.0, 1.0, 1.0),
            RgbColor::new(0, 255, 0)
        );
        assert_eq!(
            RgbColor::from_hsv(240.0, 1.0, 1.0),
            RgbColor::new(0, 0, 255)
        );
    }
}
