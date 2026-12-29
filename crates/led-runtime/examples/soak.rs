//! Real-time scheduler soak against an in-memory register bank. No driver dependencies.
use std::cell::RefCell;
use std::fs;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use led_core::{
    ApplyResult, HeaderRegisters, LedState, LedZone, LightingEffect, LightingScene, RgbColor,
};
use led_runtime::{
    FRAME_INTERVAL, LightingDevice, LightingProfiles, PlaybackRuntime, SavedLighting, SystemClock,
};

#[derive(Default)]
struct Counters {
    calls: u64,
    dual: u64,
    slow: u64,
    writes: u64,
    active: u64,
    peak: u64,
    previous: Option<Instant>,
    shortest: Option<Duration>,
    longest: Duration,
    last_slow: bool,
    shortest_after_slow: Option<Duration>,
}

struct MemoryBus {
    registers: RefCell<[u8; 256]>,
    counters: Arc<Mutex<Counters>>,
}

impl LightingDevice for MemoryBus {
    fn read(&mut self, zone: LedZone) -> Result<LedState, String> {
        HeaderRegisters::read(zone, |r| Ok(self.registers.borrow()[r as usize]))
            .map_err(|e| e.to_string())
    }

    fn apply(&mut self, frame: &[(LedZone, Option<RgbColor>)]) -> Result<ApplyResult, String> {
        let slow = {
            let mut stats = self.counters.lock().unwrap();
            stats.calls += 1;
            stats.dual += u64::from(frame.len() == 2);
            stats.active += 1;
            stats.peak = stats.peak.max(stats.active);
            let now = Instant::now();
            if let Some(last) = stats.previous.replace(now) {
                let delta = now.duration_since(last);
                stats.shortest = Some(stats.shortest.unwrap_or(delta).min(delta));
                stats.longest = stats.longest.max(delta);
                if stats.last_slow {
                    stats.shortest_after_slow =
                        Some(stats.shortest_after_slow.unwrap_or(delta).min(delta));
                }
            }
            stats.last_slow = stats.calls.is_multiple_of(97);
            stats.slow += u64::from(stats.last_slow);
            stats.last_slow
        };
        if slow {
            thread::sleep(Duration::from_millis(280));
        }
        let mut writes = 0;
        let result = HeaderRegisters::apply(
            frame,
            |r| Ok(self.registers.borrow()[r as usize]),
            |r, value| {
                self.registers.borrow_mut()[r as usize] = value;
                writes += 1;
                Ok(())
            },
        );
        let mut stats = self.counters.lock().unwrap();
        stats.writes += writes;
        stats.active -= 1;
        result.map_err(|e| e.to_string())
    }
}

fn main() {
    let seconds: u64 = std::env::args()
        .nth(1)
        .map(|s| s.parse().unwrap())
        .unwrap_or(1800);
    assert!((1..=86400).contains(&seconds));
    let dir = std::env::temp_dir().join(format!("biostar-led-soak-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("lighting.json");
    let mut profiles = LightingProfiles::new(&path);
    let mut registers = [0; 256];
    registers[0x97] = 0x24;
    registers[0x9F] = 0xA2;
    registers[0xA4] = 0x85;
    let counters = Arc::new(Mutex::new(Counters::default()));
    let spawn = |profiles| {
        PlaybackRuntime::spawn(
            MemoryBus {
                registers: RefCell::new(registers),
                counters: counters.clone(),
            },
            SystemClock::default(),
            profiles,
        )
        .unwrap()
    };
    let setting = |effect| SavedLighting {
        enabled: true,
        scene: LightingScene::new(effect, RgbColor::new(173, 145, 255), 3),
    };
    profiles
        .remember(LedZone::RgbHeader, setting(LightingEffect::Solid))
        .unwrap();
    let runtime = spawn(profiles.clone());
    assert!(runtime.handle().initialize(true, None).unwrap().connected);
    let static_seconds = seconds.min(42);
    thread::sleep(Duration::from_secs(static_seconds));
    runtime.stop();
    assert_eq!(counters.lock().unwrap().calls, 1);
    *counters.lock().unwrap() = Counters::default();
    profiles
        .remember(LedZone::RgbHeader, setting(LightingEffect::Rainbow))
        .unwrap();
    profiles
        .remember(LedZone::Io, setting(LightingEffect::Aurora))
        .unwrap();
    let runtime = spawn(profiles);
    let start = Instant::now();
    let handle = runtime.handle();
    assert!(handle.initialize(true, None).unwrap().connected);
    thread::sleep(Duration::from_secs(seconds));
    assert!(handle.snapshot().playing.iter().all(Option::is_some));
    runtime.stop();
    let elapsed = start.elapsed();
    let stats = counters.lock().unwrap();
    let theoretical = elapsed.as_millis() / FRAME_INTERVAL.as_millis() + 1;
    assert_eq!(stats.peak, 1);
    assert_eq!(stats.active, 0);
    assert!(u128::from(stats.calls) <= theoretical);
    assert!(u128::from(stats.dual) * 10 >= theoretical * 9);
    assert!(
        stats
            .shortest_after_slow
            .is_none_or(|d| d >= Duration::from_millis(280))
    );
    assert!(handle.read(LedZone::Io).is_err());
    let report = serde_json::json!({
        "device": "in-memory registers", "staticSeconds": static_seconds, "staticPeriodicCalls": 0,
        "elapsedMs": elapsed.as_millis(), "framePeriodMs": FRAME_INTERVAL.as_millis(),
        "transactions": stats.calls, "dualZoneTransactions": stats.dual, "registerWrites": stats.writes,
        "slowTransactions280ms": stats.slow, "maxConcurrent": stats.peak, "activeAtExit": stats.active,
        "minIntervalMs": stats.shortest.map(|d| d.as_millis()), "maxIntervalMs": stats.longest.as_millis(),
        "minIntervalFollowingSlowMs": stats.shortest_after_slow.map(|d| d.as_millis()),
        "wallClockFrameLimit": theoretical
    });
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
