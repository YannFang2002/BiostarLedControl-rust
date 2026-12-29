use led_core::{ApplyResult, LedState, LedZone, RgbColor};
use led_runtime::LightingDevice;

use crate::{BoardDiagnostics, LedController, LedError};

/// Only the playback thread owns the DLL and validated module. An explicit read
/// reconnects and revalidates dependencies. Every frame gets a fresh bus session.
#[derive(Default)]
pub struct HardwareDevice {
    controller: Option<LedController>,
}

impl HardwareDevice {
    fn execute<T>(
        &mut self,
        action: impl FnOnce(&LedController) -> Result<T, LedError>,
    ) -> Result<T, String> {
        let controller = match self.controller.take() {
            Some(existing) => existing,
            None => LedController::connect(&BoardDiagnostics::read()).map_err(|e| e.to_string())?,
        };
        let result = action(&controller).map_err(|e| e.to_string())?;
        self.controller = Some(controller);
        Ok(result)
    }
}

impl LightingDevice for HardwareDevice {
    fn read(&mut self, zone: LedZone) -> Result<LedState, String> {
        self.controller = None;
        self.execute(|controller| controller.read(zone))
    }

    fn apply(&mut self, frame: &[(LedZone, Option<RgbColor>)]) -> Result<ApplyResult, String> {
        self.execute(|controller| controller.apply(frame))
    }
}
