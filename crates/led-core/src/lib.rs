pub mod color;
pub mod effects;
pub mod registers;
pub mod zones;

pub use color::RgbColor;
pub use effects::{
    LightingEffect, LightingEffectOption, LightingScene, effects, get_option, sample,
};
pub use registers::{ApplyResult, HeaderRegisters, RegisterChange, RegisterError};
pub use zones::{LedState, LedZone};
