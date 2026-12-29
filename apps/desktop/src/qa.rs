//! Test harness only. Absent from the shipping binary. No OS input injection or hardware.
use crate::{model::DesktopModel, native::AppEvent};
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
};
use winit::event_loop::EventLoopProxy;

static ACTIVE: OnceLock<bool> = OnceLock::new();
static APPLY: AtomicU64 = AtomicU64::new(0);
static DUAL: AtomicU64 = AtomicU64::new(0);
static WRITES: AtomicU64 = AtomicU64::new(0);
static PAINT: AtomicU64 = AtomicU64::new(0);
static FAIL: AtomicBool = AtomicBool::new(false);

pub fn count_frame(zones: usize) -> Result<(), String> {
    APPLY.fetch_add(1, Relaxed);
    if zones == 2 {
        DUAL.fetch_add(1, Relaxed);
    }
    if FAIL.swap(false, Relaxed) {
        return Err("模拟设备写入失败，请重新读取灯区状态。".into());
    }
    Ok(())
}
pub fn count_write() {
    WRITES.fetch_add(1, Relaxed);
}
pub fn count_paint() {
    PAINT.fetch_add(1, Relaxed);
}
pub fn fail_next() {
    FAIL.store(true, Relaxed);
}

pub fn start(proxy: EventLoopProxy<AppEvent>) {
    let enabled = std::env::var("BIOSTAR_LED_QA_MODE").as_deref() == Ok("benchmark")
        && std::env::var_os("BIOSTAR_LED_PROTOTYPE_CONFIG").is_some();
    let _ = ACTIVE.set(enabled);
    if !enabled {
        return;
    }
    std::thread::spawn(move || {
        for command in std::io::stdin().lines().map_while(Result::ok) {
            if command == "exit" || proxy.send_event(AppEvent::Check(command)).is_err() {
                break;
            }
        }
        let _ = proxy.send_event(AppEvent::Exit);
    });
}

pub fn report(stage: &str, model: &DesktopModel) {
    if ACTIVE.get() != Some(&true) {
        return;
    }
    let state = &model.runtime;
    println!(
        "{} {} {} {} {} {} {} {} {} {} {}",
        stage,
        APPLY.load(Relaxed),
        DUAL.load(Relaxed),
        WRITES.load(Relaxed),
        PAINT.load(Relaxed),
        u8::from(state.connected),
        state.playing.iter().flatten().count(),
        model.selected_zone().id(),
        model.draft().color.to_hex(),
        model.draft().effect.as_str(),
        u8::from(state.profile_warning.is_some())
    );
}
