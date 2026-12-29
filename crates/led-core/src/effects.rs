use std::fmt;

use serde::{Deserialize, Serialize};

use crate::RgbColor;
use crate::color::round_byte;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum LightingEffect {
    Solid,
    Breathe,
    Blink,
    Rainbow,
    Heartbeat,
    Candle,
    Aurora,
    Sunset,
}

impl LightingEffect {
    pub const ALL: [Self; 8] = [
        Self::Solid,
        Self::Breathe,
        Self::Blink,
        Self::Rainbow,
        Self::Heartbeat,
        Self::Candle,
        Self::Aurora,
        Self::Sunset,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Breathe => "Breathe",
            Self::Blink => "Blink",
            Self::Rainbow => "Rainbow",
            Self::Heartbeat => "Heartbeat",
            Self::Candle => "Candle",
            Self::Aurora => "Aurora",
            Self::Sunset => "Sunset",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if let Ok(number) = value.parse::<usize>() {
            return Self::ALL.get(number).copied();
        }
        Self::ALL
            .into_iter()
            .find(|effect| effect.as_str().eq_ignore_ascii_case(value))
    }
}

impl fmt::Display for LightingEffect {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LightingScene {
    pub effect: LightingEffect,
    pub color: RgbColor,
    pub speed: i32,
}

impl LightingScene {
    pub const fn new(effect: LightingEffect, color: RgbColor, speed: i32) -> Self {
        Self {
            effect,
            color,
            speed,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LightingEffectOption {
    pub effect: LightingEffect,
    pub name: &'static str,
    pub description: &'static str,
    pub uses_color: bool,
}

pub const DEFAULT_SPEED: i32 = 3;

const OPTIONS: [LightingEffectOption; 8] = [
    LightingEffectOption {
        effect: LightingEffect::Solid,
        name: "常亮",
        description: "保持所选颜色。",
        uses_color: true,
    },
    LightingEffectOption {
        effect: LightingEffect::Breathe,
        name: "呼吸",
        description: "所选颜色缓慢变亮、变暗。",
        uses_color: true,
    },
    LightingEffectOption {
        effect: LightingEffect::Blink,
        name: "慢闪",
        description: "按固定节奏交替点亮和熄灭。",
        uses_color: true,
    },
    LightingEffectOption {
        effect: LightingEffect::Rainbow,
        name: "彩虹循环",
        description: "整个灯区依次渐变经过全色相。",
        uses_color: false,
    },
    LightingEffectOption {
        effect: LightingEffect::Heartbeat,
        name: "心跳",
        description: "连续两次亮度脉冲后短暂停顿。",
        uses_color: true,
    },
    LightingEffectOption {
        effect: LightingEffect::Candle,
        name: "烛光",
        description: "亮度不规则地柔和摇曳，适合暖色。",
        uses_color: true,
    },
    LightingEffectOption {
        effect: LightingEffect::Aurora,
        name: "极光",
        description: "冰蓝、青绿和紫色缓慢流转。",
        uses_color: false,
    },
    LightingEffectOption {
        effect: LightingEffect::Sunset,
        name: "暮色",
        description: "琥珀、珊瑚红和深紫渐变。",
        uses_color: false,
    },
];

const AURORA: [RgbColor; 4] = [
    RgbColor::new(29, 86, 230),
    RgbColor::new(23, 218, 176),
    RgbColor::new(94, 96, 246),
    RgbColor::new(155, 48, 210),
];

const SUNSET: [RgbColor; 4] = [
    RgbColor::new(255, 139, 24),
    RgbColor::new(250, 60, 58),
    RgbColor::new(146, 31, 112),
    RgbColor::new(64, 18, 115),
];

pub fn effects() -> &'static [LightingEffectOption] {
    &OPTIONS
}

pub fn get_option(effect: LightingEffect) -> &'static LightingEffectOption {
    &OPTIONS[effect as usize]
}

pub fn sample(scene: LightingScene, elapsed_seconds: f64) -> RgbColor {
    let time = elapsed_seconds * 1.2_f64.powf((scene.speed - DEFAULT_SPEED) as f64);
    match scene.effect {
        LightingEffect::Solid => scene.color,
        LightingEffect::Breathe => scale(
            scene.color,
            0.12 + 0.88 * (1.0 + (time * std::f64::consts::TAU / 4.8).cos()) / 2.0,
        ),
        LightingEffect::Blink => {
            if cycle(time, 2.6) < 0.5 {
                scene.color
            } else {
                RgbColor::default()
            }
        }
        LightingEffect::Rainbow => RgbColor::from_hsv(cycle(time, 9.0) * 360.0, 0.94, 1.0),
        LightingEffect::Heartbeat => scale(scene.color, heartbeat(cycle(time, 2.6))),
        LightingEffect::Candle => scale(
            scene.color,
            0.71 + 0.12 * (time * 2.9).sin()
                + 0.09 * (time * 6.1).sin()
                + 0.08 * (time * 11.7).sin(),
        ),
        LightingEffect::Aurora => sample_palette(&AURORA, cycle(time, 12.0)),
        LightingEffect::Sunset => sample_palette(&SUNSET, cycle(time, 15.0)),
    }
}

fn cycle(time: f64, seconds: f64) -> f64 {
    let cycles = time / seconds;
    cycles - cycles.floor()
}

fn heartbeat(phase: f64) -> f64 {
    0.14 + 0.86 * pulse(phase, 0.13, 0.12) + 0.58 * pulse(phase, 0.37, 0.12)
}

fn pulse(phase: f64, center: f64, width: f64) -> f64 {
    let distance = (phase - center).abs() / width;
    if distance >= 1.0 {
        0.0
    } else {
        (1.0 + (distance * std::f64::consts::PI).cos()) / 2.0
    }
}

fn scale(color: RgbColor, level: f64) -> RgbColor {
    RgbColor::new(
        round_byte(color.red as f64 * level),
        round_byte(color.green as f64 * level),
        round_byte(color.blue as f64 * level),
    )
}

fn sample_palette(palette: &[RgbColor; 4], phase: f64) -> RgbColor {
    let position = phase * palette.len() as f64;
    let index = position as usize;
    let mix = position - index as f64;
    let left = palette[index % palette.len()];
    let right = palette[(index + 1) % palette.len()];
    RgbColor::new(
        blend(left.red, right.red, mix),
        blend(left.green, right.green, mix),
        blend(left.blue, right.blue, mix),
    )
}

fn blend(start: u8, end: u8, mix: f64) -> u8 {
    round_byte(start as f64 + (end as f64 - start as f64) * mix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_and_case_insensitive_names() {
        assert_eq!(
            LightingEffect::parse("Sunset"),
            Some(LightingEffect::Sunset)
        );
        assert_eq!(
            LightingEffect::parse(" BREATHE "),
            Some(LightingEffect::Breathe)
        );
        assert_eq!(LightingEffect::parse("0"), Some(LightingEffect::Solid));
        assert_eq!(LightingEffect::parse("8"), None);
        assert_eq!(LightingEffect::parse("unknown"), None);
    }

    #[test]
    fn solid_and_palette_effects_have_expected_metadata() {
        assert_eq!(effects().len(), 8);
        assert!(get_option(LightingEffect::Solid).uses_color);
        assert!(!get_option(LightingEffect::Rainbow).uses_color);
        assert_eq!(get_option(LightingEffect::Sunset).name, "暮色");
    }
}
