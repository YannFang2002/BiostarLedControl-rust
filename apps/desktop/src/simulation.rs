use led_core::{ApplyResult, HeaderRegisters, LedState, LedZone, RgbColor};
use led_runtime::{LightingDevice, LightingProfiles};
use std::cell::RefCell;

/// The same transaction code as the controller, backed only by a register array.
pub struct SimulatedDevice {
    registers: RefCell<[u8; 256]>,
}

impl Default for SimulatedDevice {
    fn default() -> Self {
        let mut registers = [0u8; 256];
        registers[0x97] = 0x26;
        registers[0x9c..=0x9f].copy_from_slice(&[0xad, 0x91, 0xff, 0x81]);
        registers[0xa4..=0xa7].copy_from_slice(&[0x89, 0x2b, 0xb5, 0xff]);
        Self {
            registers: RefCell::new(registers),
        }
    }
}

impl SimulatedDevice {
    pub fn prototype_profiles() -> Result<LightingProfiles, String> {
        let base = led_win::local_app_data()?.join("BiostarLedControl");
        if cfg!(feature = "simulation-only")
            && let Some(path) = std::env::var_os("BIOSTAR_LED_PROTOTYPE_CONFIG")
        {
            let path = std::path::PathBuf::from(path);
            let parent = path
                .parent()
                .and_then(|dir| dir.canonicalize().ok())
                .ok_or("模拟配置的目录必须存在。")?;
            if !path.is_absolute()
                || (base.is_dir()
                    && parent.as_os_str().eq_ignore_ascii_case(
                        base.canonicalize().map_err(|e| e.to_string())?.as_os_str(),
                    ))
            {
                return Err("模拟配置必须使用独立的绝对路径。".into());
            }
            return Ok(LightingProfiles::new(path));
        }
        Ok(LightingProfiles::new(
            base.join("prototype").join("lighting.json"),
        ))
    }
}

impl LightingDevice for SimulatedDevice {
    fn read(&mut self, zone: LedZone) -> Result<LedState, String> {
        HeaderRegisters::read(zone, |r| Ok(self.registers.borrow()[r as usize]))
            .map_err(|e| e.to_string())
    }

    fn apply(&mut self, frame: &[(LedZone, Option<RgbColor>)]) -> Result<ApplyResult, String> {
        #[cfg(feature = "simulation-only")]
        crate::qa::count_frame(frame.len())?;
        HeaderRegisters::apply(
            frame,
            |r| Ok(self.registers.borrow()[r as usize]),
            |r, value| {
                self.registers.borrow_mut()[r as usize] = value;
                #[cfg(feature = "simulation-only")]
                crate::qa::count_write();
                Ok(())
            },
        )
        .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simulation_uses_reserved_bits_and_only_changes_the_chosen_zone() {
        let mut device = SimulatedDevice::default();
        let before = device.read(LedZone::RgbHeader).unwrap();
        let green = RgbColor::new(0, 255, 0);
        let states = device.apply(&[(LedZone::Io, Some(green))]).unwrap();
        assert_eq!(states[0].1, LedState::new(true, 0x89, green, true));
        assert_eq!(device.read(LedZone::RgbHeader).unwrap(), before);
        device.apply(&[(LedZone::Io, None)]).unwrap();
        assert_eq!(device.registers.borrow()[0x97], 0x26);
    }
}
