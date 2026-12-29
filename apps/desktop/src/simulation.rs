use std::path::PathBuf;

use led_core::{LedState, LedZone, RgbColor};
use led_runtime::{
    LightingDevice, LightingProfiles, PlaybackRuntime, RuntimeSnapshot, SystemClock,
};

/// A fixed two-zone device used by the P2 prototype. It has no hardware or driver access.
pub struct SimulatedDevice {
    zones: [LedState; 2],
}

impl Default for SimulatedDevice {
    fn default() -> Self {
        Self {
            zones: [
                LedState::new(true, 0x01, RgbColor::new(173, 145, 255), true),
                LedState::new(false, 0x09, RgbColor::new(43, 181, 255), true),
            ],
        }
    }
}

impl SimulatedDevice {
    pub fn spawn(profiles: LightingProfiles) -> Result<PlaybackRuntime, String> {
        PlaybackRuntime::spawn(Self::default(), SystemClock::default(), profiles)
    }

    pub fn prototype_profiles() -> LightingProfiles {
        if let Some(path) = std::env::var_os("BIOSTAR_LED_PROTOTYPE_CONFIG") {
            return LightingProfiles::new(PathBuf::from(path));
        }
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        LightingProfiles::new(
            base.join("BiostarLedControl")
                .join("prototype")
                .join("lighting.json"),
        )
    }
}

impl LightingDevice for SimulatedDevice {
    fn read(&mut self, zone: LedZone) -> Result<LedState, String> {
        Ok(self.zones[slot(zone)])
    }

    fn apply(
        &mut self,
        frame: &[(LedZone, Option<RgbColor>)],
    ) -> Result<Vec<(LedZone, LedState)>, String> {
        let mut changed = Vec::with_capacity(frame.len());
        for &(zone, color) in frame {
            let state = &mut self.zones[slot(zone)];
            match color {
                Some(color) => {
                    *state = LedState::new(true, zone.solid_mode(), color, true);
                }
                None => {
                    state.enabled = false;
                }
            }
            changed.push((zone, *state));
        }
        Ok(changed)
    }
}

fn slot(zone: LedZone) -> usize {
    match zone {
        LedZone::RgbHeader => 0,
        LedZone::Io => 1,
    }
}

pub fn initialize_runtime(
    runtime: &PlaybackRuntime,
    auto_start: bool,
    initial_zone: Option<LedZone>,
) -> Result<RuntimeSnapshot, String> {
    runtime.handle().initialize(auto_start, initial_zone)
}
