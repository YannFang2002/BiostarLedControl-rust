use std::fmt;

use crate::{LedState, LedZone, RgbColor};

pub type RegisterRead<'a> = dyn FnMut(u8) -> Result<u8, RegisterError> + 'a;
pub type RegisterWrite<'a> = dyn FnMut(u8, u8) -> Result<(), RegisterError> + 'a;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisterError {
    Io(String),
    InvalidState {
        zone: LedZone,
        mode: u8,
        switches: u8,
    },
    ReadbackMismatch {
        zone: LedZone,
    },
    Rollback {
        cause: Box<RegisterError>,
        restored: bool,
    },
}

impl RegisterError {
    pub fn io(message: impl Into<String>) -> Self {
        Self::Io(message.into())
    }
}

impl fmt::Display for RegisterError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => formatter.write_str(message),
            Self::InvalidState {
                zone,
                mode,
                switches,
            } => write!(
                formatter,
                "{} 返回无法识别的控制器状态（模式 0x{:02X}，开关 0x{:02X}）。",
                zone.name(),
                mode,
                switches
            ),
            Self::ReadbackMismatch { zone } => {
                write!(formatter, "{} 读回状态与本次设置不一致。", zone.name())
            }
            Self::Rollback { cause, restored } => {
                let status = if *restored {
                    "已恢复原灯区状态。"
                } else {
                    "灯区原状态未能确认。"
                };
                write!(formatter, "{cause} {status}")
            }
        }
    }
}

impl std::error::Error for RegisterError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Rollback { cause, .. } => Some(cause),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegisterChange {
    pub register: u8,
    pub mask: u8,
    pub original: u8,
}

pub type ApplyResult = Vec<(LedZone, LedState)>;

pub struct HeaderRegisters;

impl HeaderRegisters {
    pub const ZONE_SWITCH: u8 = 0x97;

    pub fn read<F>(zone: LedZone, mut read: F) -> Result<LedState, RegisterError>
    where
        F: FnMut(u8) -> Result<u8, RegisterError>,
    {
        read_zone(zone, &mut read)
    }

    pub fn apply<F, W>(
        colors: &[(LedZone, Option<RgbColor>)],
        mut read: F,
        mut write: W,
    ) -> Result<ApplyResult, RegisterError>
    where
        F: FnMut(u8) -> Result<u8, RegisterError>,
        W: FnMut(u8, u8) -> Result<(), RegisterError>,
    {
        let mut originals: Vec<(LedZone, LedState)> = Vec::with_capacity(colors.len());
        for &(zone, _) in colors {
            if originals.iter().any(|(existing, _)| *existing == zone) {
                return Err(RegisterError::io(format!(
                    "灯区 {} 重复出现在同一帧。",
                    zone.id()
                )));
            }
            originals.push((zone, read_zone(zone, &mut read)?));
        }

        let mut attempted: Vec<RegisterChange> = Vec::with_capacity(5 * colors.len());
        let result = (|| -> Result<ApplyResult, RegisterError> {
            for &(zone, color) in colors {
                let original = originals
                    .iter()
                    .find(|(candidate, _)| *candidate == zone)
                    .map(|(_, state)| *state)
                    .expect("preflight added every zone");
                write_zone(zone, color, original, &mut read, &mut write, &mut attempted)?;
            }

            if attempted.is_empty() {
                return Ok(originals.clone());
            }

            let mut results = Vec::with_capacity(colors.len());
            for &(zone, color) in colors {
                let confirmed = read_zone(zone, &mut read)?;
                let matches = if let Some(expected) = color {
                    confirmed.enabled && confirmed.is_solid && confirmed.color == expected
                } else {
                    !confirmed.enabled
                };
                if !matches {
                    return Err(RegisterError::ReadbackMismatch { zone });
                }
                results.push((zone, confirmed));
            }
            Ok(results)
        })();

        match result {
            Ok(states) => Ok(states),
            Err(error) if attempted.is_empty() => Err(error),
            Err(error) => {
                let restored = try_restore(&mut read, &mut write, &mut attempted, &originals);
                Err(RegisterError::Rollback {
                    cause: Box::new(error),
                    restored,
                })
            }
        }
    }
}

fn read_zone<F>(zone: LedZone, read: &mut F) -> Result<LedState, RegisterError>
where
    F: FnMut(u8) -> Result<u8, RegisterError> + ?Sized,
{
    let switches = read(HeaderRegisters::ZONE_SWITCH)?;
    let mode = read(zone.mode())?;
    let enabled = (switches & zone.enable_mask()) != 0;
    if mode == u8::MAX || switches == u8::MAX || (enabled && mode == 0) {
        return Err(RegisterError::InvalidState {
            zone,
            mode,
            switches,
        });
    }

    let color = RgbColor::new(read(zone.red())?, read(zone.green())?, read(zone.blue())?);
    Ok(LedState::new(enabled, mode, color, zone.is_solid(mode)))
}

#[allow(clippy::too_many_arguments)]
fn change<F, W>(
    register: u8,
    mask: u8,
    before: u8,
    after: u8,
    read: &mut F,
    write: &mut W,
    attempted: &mut Vec<RegisterChange>,
) -> Result<(), RegisterError>
where
    F: FnMut(u8) -> Result<u8, RegisterError> + ?Sized,
    W: FnMut(u8, u8) -> Result<(), RegisterError> + ?Sized,
{
    if (before & mask) == (after & mask) {
        return Ok(());
    }

    let current = if mask == u8::MAX {
        before
    } else {
        read(register)?
    };
    attempted.push(RegisterChange {
        register,
        mask,
        original: current,
    });
    write(register, merge(current, mask, after))
}

fn write_zone<F, W>(
    zone: LedZone,
    color: Option<RgbColor>,
    original: LedState,
    read: &mut F,
    write: &mut W,
    attempted: &mut Vec<RegisterChange>,
) -> Result<(), RegisterError>
where
    F: FnMut(u8) -> Result<u8, RegisterError> + ?Sized,
    W: FnMut(u8, u8) -> Result<(), RegisterError> + ?Sized,
{
    if let Some(selected) = color {
        change(
            zone.red(),
            u8::MAX,
            original.color.red,
            selected.red,
            read,
            write,
            attempted,
        )?;
        change(
            zone.green(),
            u8::MAX,
            original.color.green,
            selected.green,
            read,
            write,
            attempted,
        )?;
        change(
            zone.blue(),
            u8::MAX,
            original.color.blue,
            selected.blue,
            read,
            write,
            attempted,
        )?;
        change(
            zone.mode(),
            zone.mode_mask(),
            original.mode,
            zone.solid_mode(),
            read,
            write,
            attempted,
        )?;
    }

    let before = if original.enabled {
        zone.enable_mask()
    } else {
        0
    };
    let after = if color.is_some() {
        zone.enable_mask()
    } else {
        0
    };
    change(
        HeaderRegisters::ZONE_SWITCH,
        zone.enable_mask(),
        before,
        after,
        read,
        write,
        attempted,
    )
}

fn try_restore<F, W>(
    read: &mut F,
    write: &mut W,
    attempted: &mut Vec<RegisterChange>,
    originals: &[(LedZone, LedState)],
) -> bool
where
    F: FnMut(u8) -> Result<u8, RegisterError> + ?Sized,
    W: FnMut(u8, u8) -> Result<(), RegisterError> + ?Sized,
{
    while let Some(change) = attempted.pop() {
        let Ok(current) = read(change.register) else {
            continue;
        };
        if (current & change.mask) != (change.original & change.mask) {
            let _ = write(
                change.register,
                merge(current, change.mask, change.original),
            );
        }
    }

    for &(zone, original) in originals {
        let Ok(restored) = read_zone(zone, read) else {
            return false;
        };
        if restored.enabled != original.enabled
            || restored.color != original.color
            || (restored.mode & zone.mode_mask()) != (original.mode & zone.mode_mask())
        {
            return false;
        }
    }
    true
}

const fn merge(current: u8, mask: u8, value: u8) -> u8 {
    (current & !mask) | (value & mask)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_state_does_not_read_color_or_write() {
        let mut reads = 0;
        let result = HeaderRegisters::read(LedZone::Io, |register| {
            reads += 1;
            Ok(match register {
                HeaderRegisters::ZONE_SWITCH => 0x80,
                _ => 0xFF,
            })
        });
        assert!(matches!(
            result,
            Err(RegisterError::InvalidState {
                zone: LedZone::Io,
                ..
            })
        ));
        assert_eq!(reads, 2);
    }

    #[test]
    fn apply_preserves_unrelated_bits_and_is_noop_for_same_frame() {
        let registers = std::cell::RefCell::new([0u8; 256]);
        registers.borrow_mut()[HeaderRegisters::ZONE_SWITCH as usize] = 0x24;
        registers.borrow_mut()[LedZone::RgbHeader.mode() as usize] = 0xA2;
        registers.borrow_mut()[LedZone::Io.mode() as usize] = 0x85;
        let frame = [
            (LedZone::RgbHeader, Some(RgbColor::new(255, 0, 0))),
            (LedZone::Io, Some(RgbColor::new(0, 255, 0))),
        ];
        let mut writes = 0;
        let states = HeaderRegisters::apply(
            &frame,
            |register| Ok(registers.borrow()[register as usize]),
            |register, value| {
                writes += 1;
                registers.borrow_mut()[register as usize] = value;
                Ok(())
            },
        )
        .expect("frame succeeds");
        assert_eq!(writes, 6);
        assert_eq!(
            registers.borrow()[HeaderRegisters::ZONE_SWITCH as usize],
            0xA6
        );
        assert_eq!(registers.borrow()[LedZone::RgbHeader.mode() as usize], 0xA1);
        assert_eq!(registers.borrow()[LedZone::Io.mode() as usize], 0x89);
        assert_eq!(states[0].1.color, RgbColor::new(255, 0, 0));
        assert_eq!(states[1].1.color, RgbColor::new(0, 255, 0));

        let again = HeaderRegisters::apply(
            &frame,
            |register| Ok(registers.borrow()[register as usize]),
            |register, value| {
                writes += 1;
                registers.borrow_mut()[register as usize] = value;
                Ok(())
            },
        )
        .expect("same frame succeeds");
        assert_eq!(writes, 6);
        assert_eq!(again.len(), 2);
    }
}
