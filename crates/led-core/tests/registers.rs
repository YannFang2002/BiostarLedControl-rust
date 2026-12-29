use std::cell::{Cell, RefCell};

use led_core::{HeaderRegisters, LedState, LedZone, RegisterError, RgbColor};

const ZONE_SWITCH: u8 = 0x97;

struct SimulatedBusState {
    registers: [u8; 256],
    writes: Vec<(u8, u8)>,
    reads: [usize; 256],
}

type ReadHook = Box<dyn FnMut(&mut SimulatedBusState, u8) -> Result<u8, RegisterError>>;
type WriteHook = Box<dyn FnMut(&mut SimulatedBusState, u8, u8) -> Result<(), RegisterError>>;

struct SimulatedBus {
    state: RefCell<SimulatedBusState>,
    read_hook: RefCell<Option<ReadHook>>,
    write_hook: RefCell<Option<WriteHook>>,
}

impl SimulatedBus {
    fn new() -> Self {
        let mut registers = [0u8; 256];
        registers[ZONE_SWITCH as usize] = 0x24;
        registers[LedZone::RgbHeader.mode() as usize] = 0xA2;
        registers[LedZone::Io.mode() as usize] = 0x85;
        Self {
            state: RefCell::new(SimulatedBusState {
                registers,
                writes: Vec::new(),
                reads: [0; 256],
            }),
            read_hook: RefCell::new(None),
            write_hook: RefCell::new(None),
        }
    }

    fn snapshot(&self) -> [u8; 256] {
        self.state.borrow().registers
    }

    fn register(&self, register: u8) -> u8 {
        self.state.borrow().registers[register as usize]
    }

    fn set_register(&self, register: u8, value: u8) {
        self.state.borrow_mut().registers[register as usize] = value;
    }

    fn writes(&self) -> Vec<(u8, u8)> {
        self.state.borrow().writes.clone()
    }

    fn clear_writes(&self) {
        self.state.borrow_mut().writes.clear();
    }

    fn set_read_hook<F>(&self, hook: F)
    where
        F: FnMut(&mut SimulatedBusState, u8) -> Result<u8, RegisterError> + 'static,
    {
        *self.read_hook.borrow_mut() = Some(Box::new(hook));
    }

    fn set_write_hook<F>(&self, hook: F)
    where
        F: FnMut(&mut SimulatedBusState, u8, u8) -> Result<(), RegisterError> + 'static,
    {
        *self.write_hook.borrow_mut() = Some(Box::new(hook));
    }

    fn read(&self, register: u8) -> Result<u8, RegisterError> {
        let mut state = self.state.borrow_mut();
        state.reads[register as usize] += 1;
        if let Some(hook) = self.read_hook.borrow_mut().as_mut() {
            return hook(&mut state, register);
        }
        Ok(state.registers[register as usize])
    }

    fn write(&self, register: u8, value: u8) -> Result<(), RegisterError> {
        let mut state = self.state.borrow_mut();
        if let Some(hook) = self.write_hook.borrow_mut().as_mut() {
            return hook(&mut state, register, value);
        }
        apply_write(&mut state, register, value);
        Ok(())
    }

    fn apply(
        &self,
        frame: &[(LedZone, Option<RgbColor>)],
    ) -> Result<Vec<(LedZone, LedState)>, RegisterError> {
        HeaderRegisters::apply(
            frame,
            |register| self.read(register),
            |register, value| self.write(register, value),
        )
    }
}

fn apply_write(state: &mut SimulatedBusState, register: u8, value: u8) {
    state.registers[register as usize] = value;
    state.writes.push((register, value));
}

fn red() -> RgbColor {
    RgbColor::new(255, 0, 0)
}

fn green() -> RgbColor {
    RgbColor::new(0, 255, 0)
}

fn both_zones() -> [(LedZone, Option<RgbColor>); 2] {
    [
        (LedZone::RgbHeader, Some(red())),
        (LedZone::Io, Some(green())),
    ]
}

#[test]
fn initial_frame_matches_reference_write_sequence_and_noop_off() {
    let bus = SimulatedBus::new();
    let frame = both_zones();

    let states = bus.apply(&frame).expect("首帧写入成功");
    assert_eq!(
        bus.writes(),
        vec![
            (0x9C, 0xFF),
            (0x9F, 0xA1),
            (ZONE_SWITCH, 0x26),
            (0xA6, 0xFF),
            (0xA4, 0x89),
            (ZONE_SWITCH, 0xA6),
        ]
    );
    assert_eq!(states[0].0, LedZone::RgbHeader);
    assert!(states[0].1.enabled && states[0].1.is_solid);
    assert_eq!(states[0].1.color, red());
    assert_eq!(states[0].1.mode, 0xA1);
    assert_eq!(states[1].0, LedZone::Io);
    assert!(states[1].1.enabled && states[1].1.is_solid);
    assert_eq!(states[1].1.color, green());
    assert_eq!(states[1].1.mode, 0x89);
    assert_eq!(bus.register(ZONE_SWITCH), 0xA6);
    assert_eq!(bus.register(LedZone::RgbHeader.mode()), 0xA1);
    assert_eq!(bus.register(LedZone::Io.mode()), 0x89);

    bus.clear_writes();
    let same = bus.apply(&frame).expect("相同帧成功");
    assert!(bus.writes().is_empty(), "相同帧必须零写入");
    assert!(
        same.iter()
            .all(|(_, state)| state.enabled && state.is_solid)
    );

    bus.clear_writes();
    let io_off = [(LedZone::RgbHeader, Some(red())), (LedZone::Io, None)];
    let mixed = bus.apply(&io_off).expect("仅关闭 I/O 成功");
    assert_eq!(bus.writes(), vec![(ZONE_SWITCH, 0x26)]);
    assert!(mixed[0].1.enabled);
    assert!(!mixed[1].1.enabled);

    bus.clear_writes();
    let all_off = [(LedZone::RgbHeader, None), (LedZone::Io, None)];
    let off = bus.apply(&all_off).expect("全部关闭成功");
    assert_eq!(bus.writes(), vec![(ZONE_SWITCH, 0x24)]);
    assert!(off.iter().all(|(_, state)| !state.enabled));
}

#[test]
fn post_write_failures_restore_the_entire_initial_snapshot() {
    for fail_at in 1..=6 {
        let bus = SimulatedBus::new();
        let before = bus.snapshot();
        bus.set_write_hook(move |state, register, value| {
            apply_write(state, register, value);
            if state.writes.len() == fail_at {
                return Err(RegisterError::io("模拟写入失败"));
            }
            Ok(())
        });

        let error = bus.apply(&both_zones()).expect_err("写入故障必须报错");
        match &error {
            RegisterError::Rollback { cause, restored } => {
                assert!(*restored, "第 {fail_at} 次写后故障必须恢复原状态");
                assert!(matches!(cause.as_ref(), RegisterError::Io(_)));
            }
            other => panic!("第 {fail_at} 次写后故障应包装为回滚错误，实际为 {other:?}"),
        }
        assert!(error.to_string().contains("已恢复原灯区状态"));
        assert_eq!(bus.snapshot(), before, "第 {fail_at} 次写后故障应恢复快照");
    }
}

#[test]
fn write_before_failures_and_read_before_write_failures_restore_the_snapshot() {
    for fail_at in [1, 3, 6] {
        let bus = SimulatedBus::new();
        let before = bus.snapshot();
        let mut injected = false;
        bus.set_write_hook(move |state, register, value| {
            if !injected && state.writes.len() + 1 == fail_at {
                injected = true;
                return Err(RegisterError::io("模拟写前失败"));
            }
            apply_write(state, register, value);
            Ok(())
        });

        let error = bus.apply(&both_zones()).expect_err("写前故障必须报错");
        match &error {
            RegisterError::Rollback { cause, restored } => {
                assert!(*restored, "第 {fail_at} 次写前故障必须恢复原状态");
                assert!(matches!(cause.as_ref(), RegisterError::Io(_)));
            }
            other => panic!("第 {fail_at} 次写前故障应包装为回滚错误，实际为 {other:?}"),
        }
        assert_eq!(bus.snapshot(), before);
    }

    let bus = SimulatedBus::new();
    let before = bus.snapshot();
    let mode = LedZone::RgbHeader.mode();
    bus.set_read_hook(move |state, register| {
        if register == mode && state.reads[register as usize] == 2 {
            return Err(RegisterError::io("模拟写前读取失败"));
        }
        Ok(state.registers[register as usize])
    });
    let error = bus.apply(&both_zones()).expect_err("写前读取故障必须报错");
    assert!(matches!(
        &error,
        RegisterError::Rollback {
            cause,
            restored: true
        } if matches!(cause.as_ref(), RegisterError::Io(_))
    ));
    assert_eq!(bus.snapshot(), before);
}

#[test]
fn second_zone_readback_failure_rolls_back_both_zones() {
    let bus = SimulatedBus::new();
    let before = bus.snapshot();
    let injected = Cell::new(false);
    bus.set_read_hook(move |state, register| {
        if state.writes.len() == 6 && register == LedZone::Io.green() && !injected.replace(true) {
            return Ok(0);
        }
        Ok(state.registers[register as usize])
    });

    let error = bus.apply(&both_zones()).expect_err("读回不一致必须报错");
    match &error {
        RegisterError::Rollback { cause, restored } => {
            assert!(*restored);
            assert!(matches!(
                cause.as_ref(),
                RegisterError::ReadbackMismatch { zone: LedZone::Io }
            ));
        }
        other => panic!("第二灯区读回失败应包装为回滚错误，实际为 {other:?}"),
    }
    assert!(error.to_string().contains("已恢复原灯区状态"));
    assert_eq!(bus.snapshot(), before);
}

#[test]
fn rollback_write_failure_reports_unconfirmed_original_state() {
    let bus = SimulatedBus::new();
    let injected = Cell::new(false);
    bus.set_read_hook(move |state, register| {
        if state.writes.len() == 6 && register == LedZone::Io.green() && !injected.replace(true) {
            return Ok(0);
        }
        Ok(state.registers[register as usize])
    });
    bus.set_write_hook(move |state, register, value| {
        if state.writes.len() >= 6 {
            return Err(RegisterError::io("模拟回滚写入失败"));
        }
        apply_write(state, register, value);
        Ok(())
    });

    let error = bus.apply(&both_zones()).expect_err("回滚失败必须报错");
    match &error {
        RegisterError::Rollback { cause, restored } => {
            assert!(!*restored, "回滚写入失败时不得声称已恢复");
            assert!(matches!(
                cause.as_ref(),
                RegisterError::ReadbackMismatch { zone: LedZone::Io }
            ));
        }
        other => panic!("回滚失败应包装为回滚错误，实际为 {other:?}"),
    }
    assert!(error.to_string().contains("灯区原状态未能确认"));
    assert_ne!(bus.register(LedZone::RgbHeader.mode()), 0xA2);
}

#[test]
fn masked_writes_preserve_changed_reserved_bits_including_after_rollback() {
    let bus = SimulatedBus::new();
    bus.set_write_hook(move |state, register, value| {
        apply_write(state, register, value);
        if state.writes.len() == 1 {
            state.registers[LedZone::RgbHeader.mode() as usize] |= 0x40;
            state.registers[ZONE_SWITCH as usize] |= 0x18;
        }
        Ok(())
    });

    bus.apply(&both_zones()).expect("保留位变化后仍可写入");
    assert_eq!(bus.register(LedZone::RgbHeader.mode()), 0xE1);
    assert_eq!(bus.register(LedZone::Io.mode()), 0x89);
    assert_eq!(bus.register(ZONE_SWITCH), 0xBE);
    assert_eq!(bus.register(0x9C), 0xFF);
    assert_eq!(bus.register(0xA6), 0xFF);

    let bus = SimulatedBus::new();
    let injected = Cell::new(false);
    bus.set_read_hook(move |state, register| {
        if state.writes.len() == 6 && register == LedZone::Io.green() && !injected.replace(true) {
            return Ok(0);
        }
        Ok(state.registers[register as usize])
    });
    bus.set_write_hook(move |state, register, value| {
        apply_write(state, register, value);
        if state.writes.len() == 1 {
            state.registers[LedZone::RgbHeader.mode() as usize] |= 0x40;
            state.registers[ZONE_SWITCH as usize] |= 0x18;
        }
        Ok(())
    });

    let error = bus.apply(&both_zones()).expect_err("读回异常必须回滚");
    assert!(matches!(
        error,
        RegisterError::Rollback { restored: true, .. }
    ));
    assert_eq!(bus.register(LedZone::RgbHeader.mode()), 0xE2);
    assert_eq!(bus.register(LedZone::Io.mode()), 0x85);
    assert_eq!(bus.register(ZONE_SWITCH), 0x3C);
    assert_eq!(bus.register(0x9C), 0x00);
    assert_eq!(bus.register(0xA6), 0x00);
}

#[test]
fn second_zone_preflight_invalid_state_prevents_any_write() {
    let bus = SimulatedBus::new();
    bus.set_register(LedZone::Io.mode(), 0xFF);
    let before = bus.snapshot();

    let error = bus
        .apply(&both_zones())
        .expect_err("第二灯区非法状态必须拒绝");
    assert!(matches!(
        error,
        RegisterError::InvalidState {
            zone: LedZone::Io,
            mode: 0xFF,
            switches: 0x24
        }
    ));
    assert!(bus.writes().is_empty());
    assert_eq!(bus.snapshot(), before);
}

#[test]
fn invalid_mode_and_switch_reads_stop_before_color_registers() {
    let bus = SimulatedBus::new();
    bus.set_register(LedZone::Io.mode(), 0xFF);
    let error = HeaderRegisters::read(LedZone::Io, |register| bus.read(register))
        .expect_err("模式 0xFF 必须拒绝");
    assert!(matches!(
        error,
        RegisterError::InvalidState {
            zone: LedZone::Io,
            mode: 0xFF,
            switches: 0x24
        }
    ));
    assert_eq!(
        bus.state.borrow().reads[LedZone::Io.red() as usize],
        0,
        "非法状态不得继续读取颜色寄存器"
    );

    let bus = SimulatedBus::new();
    bus.set_register(ZONE_SWITCH, 0xFF);
    let error = HeaderRegisters::read(LedZone::RgbHeader, |register| bus.read(register))
        .expect_err("开关 0xFF 必须拒绝");
    assert!(matches!(
        error,
        RegisterError::InvalidState {
            zone: LedZone::RgbHeader,
            switches: 0xFF,
            ..
        }
    ));
    assert_eq!(
        bus.state.borrow().reads[LedZone::RgbHeader.red() as usize],
        0
    );
}

#[test]
fn both_zones_all_channels_change_keeps_unrelated_bits_and_order() {
    let bus = SimulatedBus::new();
    let h1 = RgbColor::new(0x11, 0x22, 0x33);
    let io = RgbColor::new(0x44, 0x55, 0x66);
    let states = bus
        .apply(&[(LedZone::RgbHeader, Some(h1)), (LedZone::Io, Some(io))])
        .expect("双区全通道变化应成功");

    assert_eq!(
        bus.writes(),
        vec![
            (0x9C, 0x11),
            (0x9D, 0x22),
            (0x9E, 0x33),
            (0x9F, 0xA1),
            (ZONE_SWITCH, 0x26),
            (0xA5, 0x44),
            (0xA6, 0x55),
            (0xA7, 0x66),
            (0xA4, 0x89),
            (ZONE_SWITCH, 0xA6),
        ]
    );
    assert_eq!(states[0].1.color, h1);
    assert_eq!(states[1].1.color, io);
    assert!(
        states
            .iter()
            .all(|(_, state)| state.enabled && state.is_solid)
    );
}
