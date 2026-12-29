use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use led_core::{LedState, LedZone, LightingScene, RgbColor, sample};

use crate::profile::{LightingProfiles, SavedLighting, zone_slot};
use crate::scheduler::FrameScheduler;

pub const FRAME_INTERVAL: Duration = Duration::from_millis(190);
const WORKER_CLOSED: &str = "灯光播放后台已停止。";

pub trait LightingDevice: 'static {
    fn read(&mut self, zone: LedZone) -> Result<LedState, String>;

    fn apply(
        &mut self,
        frame: &[(LedZone, Option<RgbColor>)],
    ) -> Result<Vec<(LedZone, LedState)>, String>;
}

pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> Duration;
}

#[derive(Clone, Copy, Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl Default for SystemClock {
    fn default() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimeSnapshot {
    pub selected_zone: LedZone,
    pub connected: bool,
    pub busy: bool,
    pub device_state: Option<LedState>,
    pub message: String,
    pub profile_warning: Option<String>,
    pub playing: [Option<LightingScene>; 2],
    pub saved: [Option<SavedLighting>; 2],
}

impl Default for RuntimeSnapshot {
    fn default() -> Self {
        Self {
            selected_zone: LedZone::RgbHeader,
            connected: false,
            busy: false,
            device_state: None,
            message: String::new(),
            profile_warning: None,
            playing: [None, None],
            saved: [None, None],
        }
    }
}

impl RuntimeSnapshot {
    pub fn playing_scene(&self, zone: LedZone) -> Option<LightingScene> {
        self.playing[zone_slot(zone)]
    }

    pub fn saved(&self, zone: LedZone) -> Option<SavedLighting> {
        self.saved[zone_slot(zone)]
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplyOutcome {
    pub confirmed: Option<LedState>,
    pub profile_saved: bool,
    pub warning: Option<String>,
    pub snapshot: RuntimeSnapshot,
}

/// Non-blocking commands used by the native event loop. Every submission has one completion.
#[derive(Debug, Clone, Copy)]
pub enum PlaybackRequest {
    Initialize {
        auto_start: bool,
        initial_zone: Option<LedZone>,
    },
    Read(LedZone),
    Apply(LedZone, SavedLighting),
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum PlaybackEvent {
    Completed,
    PlaybackFailed,
}

enum Command {
    Post(PlaybackRequest),
    Initialize {
        auto_start: bool,
        initial_zone: Option<LedZone>,
        reply: Sender<Result<RuntimeSnapshot, String>>,
    },
    Read {
        zone: LedZone,
        reply: Sender<Result<RuntimeSnapshot, String>>,
    },
    Apply {
        zone: LedZone,
        lighting: SavedLighting,
        reply: Sender<Result<ApplyOutcome, String>>,
    },
    Tick {
        reply: Sender<Result<RuntimeSnapshot, String>>,
    },
    Shutdown {
        reply: Sender<RuntimeSnapshot>,
    },
}

#[derive(Clone)]
pub struct PlaybackHandle {
    commands: Sender<Command>,
    snapshot: Arc<Mutex<RuntimeSnapshot>>,
}

impl PlaybackHandle {
    pub fn post(&self, request: PlaybackRequest) -> Result<(), String> {
        self.commands
            .send(Command::Post(request))
            .map_err(|_| WORKER_CLOSED.to_owned())
    }

    pub fn snapshot(&self) -> RuntimeSnapshot {
        lock_snapshot(&self.snapshot).clone()
    }

    pub fn initialize(
        &self,
        auto_start: bool,
        initial_zone: Option<LedZone>,
    ) -> Result<RuntimeSnapshot, String> {
        self.request(|reply| Command::Initialize {
            auto_start,
            initial_zone,
            reply,
        })
    }

    pub fn read(&self, zone: LedZone) -> Result<RuntimeSnapshot, String> {
        self.request(|reply| Command::Read { zone, reply })
    }

    pub fn apply(&self, zone: LedZone, lighting: SavedLighting) -> Result<ApplyOutcome, String> {
        self.request(|reply| Command::Apply {
            zone,
            lighting,
            reply,
        })
    }

    pub fn tick(&self) -> Result<RuntimeSnapshot, String> {
        self.request(|reply| Command::Tick { reply })
    }

    fn request<T, F>(&self, command: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(Sender<Result<T, String>>) -> Command,
    {
        let (reply, response) = mpsc::channel();
        self.commands
            .send(command(reply))
            .map_err(|_| WORKER_CLOSED.to_owned())?;
        response.recv().map_err(|_| WORKER_CLOSED.to_owned())?
    }
}

pub struct PlaybackRuntime {
    handle: PlaybackHandle,
    join: Option<JoinHandle<()>>,
}

impl PlaybackRuntime {
    pub fn spawn<D, C>(device: D, clock: C, profiles: LightingProfiles) -> Result<Self, String>
    where
        D: LightingDevice + Send,
        C: Clock,
    {
        Self::spawn_with(move || device, clock, profiles, |_| {})
    }

    /// Constructs and drops a thread-affine device on its owning worker. The notification
    /// must only enqueue a UI event, never wait for another command on this worker.
    pub fn spawn_with<D: LightingDevice, C: Clock>(
        create_device: impl FnOnce() -> D + Send + 'static,
        clock: C,
        profiles: LightingProfiles,
        notify: impl Fn(PlaybackEvent) + Send + 'static,
    ) -> Result<Self, String> {
        let snapshot = Arc::new(Mutex::new(RuntimeSnapshot {
            saved: profiles.all(),
            ..RuntimeSnapshot::default()
        }));
        let (commands, receiver) = mpsc::channel();
        let handle = PlaybackHandle {
            commands,
            snapshot: Arc::clone(&snapshot),
        };
        let worker_snapshot = Arc::clone(&snapshot);
        let join = thread::Builder::new()
            .name("biostar-led-playback".to_owned())
            .spawn(move || {
                Worker {
                    device: create_device(),
                    initialized: false,
                    notify: Box::new(notify),
                    clock,
                    profiles,
                    scheduler: FrameScheduler::default(),
                    snapshot: worker_snapshot,
                }
                .run(receiver);
            })
            .map_err(|error| format!("无法启动灯光播放线程（{error}）。"))?;
        Ok(Self {
            handle,
            join: Some(join),
        })
    }

    pub fn handle(&self) -> PlaybackHandle {
        self.handle.clone()
    }

    pub fn stop(mut self) -> RuntimeSnapshot {
        self.shutdown()
    }

    fn shutdown(&mut self) -> RuntimeSnapshot {
        let Some(join) = self.join.take() else {
            return self.handle.snapshot();
        };
        let (reply, response) = mpsc::channel();
        let snapshot = if self
            .handle
            .commands
            .send(Command::Shutdown { reply })
            .is_ok()
        {
            response.recv().unwrap_or_else(|_| self.handle.snapshot())
        } else {
            self.handle.snapshot()
        };
        let _ = join.join();
        snapshot
    }
}

impl Drop for PlaybackRuntime {
    fn drop(&mut self) {
        if self.join.is_some() {
            let _ = self.shutdown();
        }
    }
}

struct Worker<D, C> {
    device: D,
    initialized: bool,
    notify: Box<dyn Fn(PlaybackEvent)>,
    clock: C,
    profiles: LightingProfiles,
    scheduler: FrameScheduler,
    snapshot: Arc<Mutex<RuntimeSnapshot>>,
}

impl<D, C> Worker<D, C>
where
    D: LightingDevice,
    C: Clock,
{
    fn run(mut self, receiver: mpsc::Receiver<Command>) {
        let mut next_tick: Option<Instant> = None;
        loop {
            let wait = next_tick.map(|deadline| deadline.saturating_duration_since(Instant::now()));
            let command = match wait {
                Some(timeout) => match receiver.recv_timeout(timeout) {
                    Ok(command) => Some(command),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                None => match receiver.recv() {
                    Ok(command) => Some(command),
                    Err(_) => break,
                },
            };

            match command {
                Some(command) => {
                    if !self.handle_command(command) {
                        break;
                    }
                    next_tick = self.needs_timer().then(|| Instant::now() + FRAME_INTERVAL);
                }
                None => {
                    let previous = next_tick.unwrap_or_else(Instant::now);
                    self.process_due_frame();
                    if !self.current_snapshot().connected {
                        (self.notify)(PlaybackEvent::PlaybackFailed);
                    }
                    next_tick = self
                        .needs_timer()
                        .then(|| next_deadline(previous, Instant::now()));
                }
            }
        }
    }

    fn handle_command(&mut self, command: Command) -> bool {
        match command {
            Command::Post(request) => {
                match request {
                    PlaybackRequest::Initialize {
                        auto_start,
                        initial_zone,
                    } => {
                        self.initialize(auto_start, initial_zone);
                    }
                    PlaybackRequest::Read(zone) => self.read(zone),
                    PlaybackRequest::Apply(zone, lighting) => {
                        self.apply(zone, lighting);
                    }
                }
                (self.notify)(PlaybackEvent::Completed);
                true
            }
            Command::Initialize {
                auto_start,
                initial_zone,
                reply,
            } => {
                let _ = reply.send(Ok(self.initialize(auto_start, initial_zone)));
                true
            }
            Command::Read { zone, reply } => {
                self.read(zone);
                let _ = reply.send(Ok(self.current_snapshot()));
                true
            }
            Command::Apply {
                zone,
                lighting,
                reply,
            } => {
                let _ = reply.send(Ok(self.apply(zone, lighting)));
                true
            }
            Command::Tick { reply } => {
                self.process_due_frame();
                let _ = reply.send(Ok(self.current_snapshot()));
                true
            }
            Command::Shutdown { reply } => {
                self.scheduler.clear();
                self.update(|snapshot| {
                    snapshot.connected = false;
                    snapshot.busy = false;
                    snapshot.device_state = None;
                    snapshot.playing = [None, None];
                });
                let _ = reply.send(self.current_snapshot());
                false
            }
        }
    }

    fn initialize(&mut self, auto_start: bool, initial_zone: Option<LedZone>) -> RuntimeSnapshot {
        if self.initialized {
            return self.current_snapshot();
        }
        self.initialized = true;
        let warning = self.profiles.reload();
        self.update(|snapshot| {
            snapshot.profile_warning = warning;
            snapshot.saved = self.profiles.all();
        });

        let settings: Vec<_> = LedZone::ALL
            .into_iter()
            .filter_map(|zone| self.profiles.get(zone).map(|setting| (zone, setting)))
            .collect();
        if auto_start && !settings.is_empty() {
            self.write_settings(settings[0].0, &settings, false);
        } else {
            self.read(initial_zone.unwrap_or(LedZone::RgbHeader));
        }
        self.current_snapshot()
    }

    fn read(&mut self, zone: LedZone) {
        self.update(|snapshot| {
            snapshot.selected_zone = zone;
            snapshot.busy = true;
            snapshot.device_state = None;
            snapshot.message = "正在读取灯区状态…".to_owned();
        });

        match self.device.read(zone) {
            Ok(state) => self.update(|snapshot| {
                snapshot.connected = true;
                snapshot.busy = false;
                snapshot.device_state = Some(state);
                snapshot.message = format!("已读取 {} 的控制器状态。", zone.name());
                snapshot.playing = self.scheduler.scenes();
            }),
            Err(error) => self.disconnect(error),
        }
    }

    fn apply(&mut self, zone: LedZone, lighting: SavedLighting) -> ApplyOutcome {
        // A timed frame may have failed while this command was waiting in the queue.
        // Preserve the underlying failure and require an explicit read before writing.
        if !self.current_snapshot().connected {
            return self.failed_apply();
        }
        self.write_settings(zone, &[(zone, lighting)], true)
    }

    fn write_settings(
        &mut self,
        selected: LedZone,
        settings: &[(LedZone, SavedLighting)],
        remember: bool,
    ) -> ApplyOutcome {
        let activity = if remember {
            if settings[0].1.enabled {
                "正在应用灯效…"
            } else {
                "正在关灯…"
            }
        } else {
            "正在恢复已保存的灯光…"
        };
        self.update(|snapshot| {
            snapshot.selected_zone = selected;
            snapshot.busy = true;
            snapshot.device_state = None;
            snapshot.message = activity.to_owned();
        });

        let frame: Vec<_> = settings
            .iter()
            .map(|&(zone, lighting)| (zone, lighting.enabled.then(|| sample(lighting.scene, 0.0))))
            .collect();
        let states = match self.device.apply(&frame) {
            Ok(states) => states,
            Err(error) => {
                self.disconnect(error);
                return self.failed_apply();
            }
        };
        if let Err(error) = validate_confirmation(&frame, &states) {
            self.disconnect(error);
            return self.failed_apply();
        }

        let started = self.clock.now();
        for &(zone, lighting) in settings {
            let state = state_for(&states, zone).expect("confirmed frame contains every zone");
            self.scheduler
                .replace_after_apply(zone, lighting, state.color, started);
        }
        let selected_state = state_for(&states, selected);

        let mut profile_saved = false;
        let mut warning = None;
        if remember {
            let (zone, lighting) = settings[0];
            match self.profiles.remember(zone, lighting) {
                Ok(()) => profile_saved = true,
                Err(error) => warning = Some(error),
            }
        }

        let message = if !remember {
            "已恢复各灯区保存的灯光设置。".to_owned()
        } else if self.scheduler.scene(selected).is_some() {
            "软件灯效播放中，关闭窗口后将在托盘继续播放。".to_owned()
        } else if settings[0].1.enabled {
            format!("{} 已设为常亮。", selected.name())
        } else {
            format!("{} 已关闭。", selected.name())
        };
        self.update(|snapshot| {
            snapshot.connected = true;
            snapshot.busy = false;
            snapshot.device_state = selected_state;
            snapshot.message = message;
            snapshot.playing = self.scheduler.scenes();
            snapshot.saved = self.profiles.all();
            if remember {
                snapshot.profile_warning = warning.clone();
            }
        });

        ApplyOutcome {
            confirmed: selected_state,
            profile_saved,
            warning,
            snapshot: self.current_snapshot(),
        }
    }

    fn failed_apply(&self) -> ApplyOutcome {
        ApplyOutcome {
            confirmed: None,
            profile_saved: false,
            warning: None,
            snapshot: self.current_snapshot(),
        }
    }

    fn process_due_frame(&mut self) {
        if !self.current_snapshot().connected || self.scheduler.is_empty() {
            return;
        }
        let due = self.scheduler.due_frame(self.clock.now());
        if due.is_empty() {
            return;
        }
        let frame: Vec<_> = due
            .into_iter()
            .map(|(zone, color)| (zone, Some(color)))
            .collect();
        let states = match self.device.apply(&frame) {
            Ok(states) => states,
            Err(error) => {
                self.disconnect(error);
                return;
            }
        };
        if let Err(error) = validate_confirmation(&frame, &states) {
            self.disconnect(error);
            return;
        }

        self.scheduler.confirm(&states);
        let selected = self.current_snapshot().selected_zone;
        let selected_state = state_for(&states, selected);
        self.update(|snapshot| {
            snapshot.connected = true;
            if let Some(state) = selected_state {
                snapshot.device_state = Some(state);
            }
            snapshot.playing = self.scheduler.scenes();
        });
    }

    fn disconnect(&mut self, error: String) {
        self.scheduler.clear();
        self.update(|snapshot| {
            snapshot.connected = false;
            snapshot.busy = false;
            snapshot.device_state = None;
            snapshot.message = error;
            snapshot.playing = [None, None];
        });
    }

    fn needs_timer(&self) -> bool {
        let snapshot = lock_snapshot(&self.snapshot);
        snapshot.connected && !self.scheduler.is_empty()
    }

    fn current_snapshot(&self) -> RuntimeSnapshot {
        lock_snapshot(&self.snapshot).clone()
    }

    fn update<F>(&self, update: F)
    where
        F: FnOnce(&mut RuntimeSnapshot),
    {
        let mut snapshot = lock_snapshot(&self.snapshot);
        update(&mut snapshot);
    }
}

fn validate_confirmation(
    frame: &[(LedZone, Option<RgbColor>)],
    states: &[(LedZone, LedState)],
) -> Result<(), String> {
    if states.len() != frame.len() {
        return Err("设备返回了不完整的状态。".to_owned());
    }
    for &(zone, requested) in frame {
        let mut matching = states.iter().filter(|(candidate, _)| *candidate == zone);
        let Some(&(_, state)) = matching.next() else {
            return Err(format!("设备未返回 {} 的状态。", zone.name()));
        };
        if matching.next().is_some() {
            return Err(format!("设备重复返回了 {} 的状态。", zone.name()));
        }
        let matches = match requested {
            Some(color) => state.enabled && state.is_solid && state.color == color,
            None => !state.enabled,
        };
        if !matches {
            return Err(format!("{} 返回状态与本次设置不一致。", zone.name()));
        }
    }
    Ok(())
}

fn state_for(states: &[(LedZone, LedState)], zone: LedZone) -> Option<LedState> {
    states
        .iter()
        .find_map(|&(candidate, state)| (candidate == zone).then_some(state))
}

fn next_deadline(previous: Instant, now: Instant) -> Instant {
    let mut deadline = previous + FRAME_INTERVAL;
    while deadline <= now {
        deadline += FRAME_INTERVAL;
    }
    deadline
}

fn lock_snapshot(snapshot: &Mutex<RuntimeSnapshot>) -> MutexGuard<'_, RuntimeSnapshot> {
    snapshot
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
    use std::thread;
    use std::time::{Duration, Instant};

    use led_core::{
        HeaderRegisters, LedState, LedZone, LightingEffect, LightingScene, RgbColor, sample,
    };

    use super::{
        Clock, FRAME_INTERVAL, LightingDevice, PlaybackHandle, PlaybackRuntime,
        validate_confirmation,
    };
    use crate::profile::{LightingProfiles, SavedLighting};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDirectory(PathBuf);

    impl TempDirectory {
        fn new() -> Self {
            let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "biostar-led-playback-test-{}-{sequence}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create test directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[derive(Clone, Default)]
    struct ManualClock {
        nanos: Arc<AtomicU64>,
    }

    impl ManualClock {
        fn advance(&self, duration: Duration) {
            self.nanos
                .fetch_add(duration.as_nanos() as u64, Ordering::Relaxed);
        }
    }

    impl Clock for ManualClock {
        fn now(&self) -> Duration {
            Duration::from_nanos(self.nanos.load(Ordering::Relaxed))
        }
    }

    struct FakeState {
        registers: [u8; 256],
        read_calls: usize,
        apply_calls: usize,
        frames: Vec<Vec<(LedZone, Option<RgbColor>)>>,
        fail_next_apply: bool,
        fail_next_read: bool,
        block_next_apply: bool,
        apply_entered: bool,
        release_apply: bool,
        in_flight: usize,
        max_in_flight: usize,
    }

    impl Default for FakeState {
        fn default() -> Self {
            let mut registers = [0u8; 256];
            registers[0x97] = 0x24;
            registers[LedZone::RgbHeader.mode() as usize] = 0xA2;
            registers[LedZone::Io.mode() as usize] = 0x85;
            Self {
                registers,
                read_calls: 0,
                apply_calls: 0,
                frames: Vec::new(),
                fail_next_apply: false,
                fail_next_read: false,
                block_next_apply: false,
                apply_entered: false,
                release_apply: false,
                in_flight: 0,
                max_in_flight: 0,
            }
        }
    }

    struct FakeControl {
        state: Mutex<FakeState>,
        changed: Condvar,
    }

    impl FakeControl {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                state: Mutex::new(FakeState::default()),
                changed: Condvar::new(),
            })
        }

        fn lock(&self) -> MutexGuard<'_, FakeState> {
            self.state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        }

        fn apply_calls(&self) -> usize {
            self.lock().apply_calls
        }

        fn frames(&self) -> Vec<Vec<(LedZone, Option<RgbColor>)>> {
            self.lock().frames.clone()
        }

        fn set_fail_next_apply(&self) {
            self.lock().fail_next_apply = true;
        }

        fn set_fail_next_read(&self) {
            self.lock().fail_next_read = true;
        }

        fn block_next_apply(&self) {
            let mut state = self.lock();
            state.block_next_apply = true;
            state.apply_entered = false;
            state.release_apply = false;
        }

        fn wait_for_apply_entered(&self) {
            let deadline = Instant::now() + Duration::from_secs(2);
            let mut state = self.lock();
            while !state.apply_entered {
                let remaining = deadline.saturating_duration_since(Instant::now());
                assert!(!remaining.is_zero(), "等待模拟设备开始写入超时");
                let (next, _) = self.changed.wait_timeout(state, remaining).unwrap();
                state = next;
            }
        }

        fn release_apply(&self) {
            self.lock().release_apply = true;
            self.changed.notify_all();
        }

        fn max_in_flight(&self) -> usize {
            self.lock().max_in_flight
        }

        fn register(&self, register: u8) -> u8 {
            self.lock().registers[register as usize]
        }
    }

    struct FakeDevice {
        control: Arc<FakeControl>,
    }

    impl LightingDevice for FakeDevice {
        fn read(&mut self, zone: LedZone) -> Result<LedState, String> {
            let mut state = self.control.lock();
            state.read_calls += 1;
            if state.fail_next_read {
                state.fail_next_read = false;
                return Err("模拟读取失败".to_owned());
            }
            let registers = state.registers;
            HeaderRegisters::read(zone, |register| Ok(registers[register as usize]))
                .map_err(|error| error.to_string())
        }

        fn apply(
            &mut self,
            frame: &[(LedZone, Option<RgbColor>)],
        ) -> Result<Vec<(LedZone, LedState)>, String> {
            let mut state = self.control.lock();
            state.apply_calls += 1;
            state.frames.push(frame.to_vec());
            state.in_flight += 1;
            state.max_in_flight = state.max_in_flight.max(state.in_flight);
            self.control.changed.notify_all();

            if state.block_next_apply {
                state.apply_entered = true;
                self.control.changed.notify_all();
                while !state.release_apply {
                    state = self.control.changed.wait(state).unwrap();
                }
                state.block_next_apply = false;
                state.apply_entered = false;
                state.release_apply = false;
            }

            let result = if state.fail_next_apply {
                state.fail_next_apply = false;
                Err("模拟写入失败".to_owned())
            } else {
                let registers = std::cell::RefCell::new(state.registers);
                let result = HeaderRegisters::apply(
                    frame,
                    |register| Ok(registers.borrow()[register as usize]),
                    |register, value| {
                        registers.borrow_mut()[register as usize] = value;
                        Ok(())
                    },
                );
                state.registers = registers.into_inner();
                result.map_err(|error| error.to_string())
            };
            state.in_flight -= 1;
            result
        }
    }

    fn red() -> RgbColor {
        RgbColor::new(255, 0, 0)
    }

    fn green() -> RgbColor {
        RgbColor::new(0, 255, 0)
    }

    fn dynamic(effect: LightingEffect, color: RgbColor, speed: i32) -> SavedLighting {
        SavedLighting {
            enabled: true,
            scene: LightingScene::new(effect, color, speed),
        }
    }

    fn solid(color: RgbColor) -> SavedLighting {
        dynamic(LightingEffect::Solid, color, 3)
    }

    fn off(scene: LightingScene) -> SavedLighting {
        SavedLighting {
            enabled: false,
            scene,
        }
    }

    fn spawn_runtime(
        path: PathBuf,
        clock: ManualClock,
    ) -> (PlaybackRuntime, PlaybackHandle, Arc<FakeControl>) {
        let control = FakeControl::new();
        let device = FakeDevice {
            control: Arc::clone(&control),
        };
        let runtime = PlaybackRuntime::spawn(device, clock, LightingProfiles::new(path)).unwrap();
        let handle = runtime.handle();
        (runtime, handle, control)
    }

    #[test]
    fn auto_start_restores_both_zones_and_skips_unchanged_or_static_zones() {
        let temp = TempDirectory::new();
        let path = temp.path().join("lighting.json");
        let h1 = dynamic(LightingEffect::Breathe, red(), 3);
        let io = dynamic(LightingEffect::Blink, green(), 3);
        fs::write(
            &path,
            r#"{
              "led-h1": {"enabled": true, "effect": "Breathe", "color": "FF0000", "speed": 3},
              "led-io": {"enabled": true, "effect": "Blink", "color": "00FF00", "speed": 3}
            }"#,
        )
        .unwrap();
        let clock = ManualClock::default();
        let (_runtime, handle, control) = spawn_runtime(path, clock.clone());

        let snapshot = handle.initialize(true, None).unwrap();
        assert_eq!(snapshot.selected_zone, LedZone::RgbHeader);
        assert!(snapshot.connected && !snapshot.busy);
        assert_eq!(snapshot.playing_scene(LedZone::RgbHeader), Some(h1.scene));
        assert_eq!(snapshot.playing_scene(LedZone::Io), Some(io.scene));
        assert_eq!(snapshot.saved(LedZone::RgbHeader), Some(h1));
        assert_eq!(snapshot.saved(LedZone::Io), Some(io));
        assert_eq!(snapshot.profile_warning, None);
        assert_eq!(snapshot.device_state.unwrap().color, red());
        assert_eq!(control.apply_calls(), 1);
        assert_eq!(
            control.frames()[0],
            vec![
                (LedZone::RgbHeader, Some(red())),
                (LedZone::Io, Some(green()))
            ]
        );

        clock.advance(FRAME_INTERVAL);
        let snapshot = handle.tick().unwrap();
        assert_eq!(control.apply_calls(), 2);
        let expected = sample(h1.scene, 0.19);
        assert_eq!(
            control.frames()[1],
            vec![(LedZone::RgbHeader, Some(expected))]
        );
        assert_eq!(snapshot.device_state.unwrap().color, expected);
        assert_eq!(control.register(LedZone::RgbHeader.red()), expected.red);

        handle.tick().unwrap();
        assert_eq!(control.apply_calls(), 2, "相同采样时间不应重复写入");

        let outcome = handle.apply(LedZone::RgbHeader, solid(green())).unwrap();
        assert!(outcome.profile_saved);
        assert_eq!(outcome.warning, None);
        assert_eq!(outcome.confirmed.unwrap().color, green());
        assert_eq!(outcome.snapshot.playing_scene(LedZone::RgbHeader), None);
        assert_eq!(outcome.snapshot.playing_scene(LedZone::Io), Some(io.scene));
        assert_eq!(
            control.frames().last().unwrap(),
            &vec![(LedZone::RgbHeader, Some(green()))]
        );

        clock.advance(Duration::from_millis(1_330));
        handle.tick().unwrap();
        let expected_io = sample(io.scene, 1.52);
        assert_eq!(
            control.frames().last().unwrap(),
            &vec![(LedZone::Io, Some(expected_io))]
        );

        let outcome = handle.apply(LedZone::RgbHeader, off(h1.scene)).unwrap();
        assert_eq!(
            control.frames().last().unwrap(),
            &vec![(LedZone::RgbHeader, None)]
        );
        assert_eq!(outcome.snapshot.playing_scene(LedZone::RgbHeader), None);
        assert_eq!(outcome.snapshot.playing_scene(LedZone::Io), Some(io.scene));

        let outcome = handle.apply(LedZone::Io, solid(green())).unwrap();
        assert_eq!(outcome.snapshot.playing_scene(LedZone::Io), None);
        let calls = control.apply_calls();
        clock.advance(Duration::from_secs(10));
        handle.tick().unwrap();
        assert_eq!(control.apply_calls(), calls, "全部静止或关闭后不再写入");
    }

    #[test]
    fn slow_frame_and_manual_apply_never_overlap_and_skip_stale_frames() {
        let temp = TempDirectory::new();
        let clock = ManualClock::default();
        let (_runtime, handle, control) =
            spawn_runtime(temp.path().join("lighting.json"), clock.clone());
        let initial = handle.initialize(false, Some(LedZone::RgbHeader)).unwrap();
        assert!(initial.connected);
        assert_eq!(control.apply_calls(), 0, "普通读取不写寄存器");

        let h1 = dynamic(LightingEffect::Breathe, red(), 3);
        let io = dynamic(LightingEffect::Breathe, green(), 3);
        handle.apply(LedZone::RgbHeader, h1).unwrap();
        handle.apply(LedZone::Io, io).unwrap();
        assert_eq!(control.apply_calls(), 2);

        clock.advance(FRAME_INTERVAL);
        control.block_next_apply();
        let tick_handle = handle.clone();
        let tick_thread = thread::spawn(move || tick_handle.tick().unwrap());
        control.wait_for_apply_entered();
        assert_eq!(control.apply_calls(), 3);

        let (done, response) = mpsc::channel();
        let apply_handle = handle.clone();
        let manual = thread::spawn(move || {
            let result = apply_handle.apply(LedZone::Io, off(io.scene));
            let _ = done.send(result);
        });
        thread::sleep(Duration::from_millis(60));
        assert!(
            response.try_recv().is_err(),
            "自动帧未结束前手动操作必须等待"
        );

        clock.advance(Duration::from_millis(570));
        control.release_apply();
        tick_thread.join().unwrap();
        let outcome = response
            .recv_timeout(Duration::from_secs(5))
            .expect("手动操作应在自动帧结束后完成")
            .unwrap();
        manual.join().unwrap();

        assert!(!outcome.confirmed.unwrap().enabled);
        assert_eq!(control.max_in_flight(), 1);
        let frames = control.frames();
        assert_eq!(
            frames[2],
            vec![
                (LedZone::RgbHeader, Some(sample(h1.scene, 0.19))),
                (LedZone::Io, Some(sample(io.scene, 0.19)))
            ],
            "慢设备写入期间不追加过期帧"
        );
        assert_eq!(
            frames[3],
            vec![(LedZone::Io, None)],
            "手动关灯只提交所选灯区"
        );
        let snapshot = handle.snapshot();
        assert_eq!(snapshot.selected_zone, LedZone::Io);
        assert_eq!(snapshot.playing_scene(LedZone::RgbHeader), Some(h1.scene));
        assert_eq!(snapshot.playing_scene(LedZone::Io), None);
        assert_eq!(snapshot.saved(LedZone::Io), Some(off(io.scene)));

        clock.advance(FRAME_INTERVAL);
        handle.tick().unwrap();
        let frames = control.frames();
        assert_eq!(
            frames.last().unwrap(),
            &vec![(
                LedZone::RgbHeader,
                Some(sample(h1.scene, clock.now().as_secs_f64()))
            )],
            "恢复后的下一帧直接使用当前时钟，不补发积压帧"
        );
        assert_eq!(frames.len(), 5);
    }

    #[test]
    fn device_failure_stops_playback_keeps_profile_and_read_reconnects() {
        let temp = TempDirectory::new();
        let path = temp.path().join("lighting.json");
        let clock = ManualClock::default();
        let (_runtime, handle, control) = spawn_runtime(path.clone(), clock.clone());
        handle.initialize(false, Some(LedZone::RgbHeader)).unwrap();
        let h1 = dynamic(LightingEffect::Breathe, red(), 3);
        handle.apply(LedZone::RgbHeader, h1).unwrap();
        assert_eq!(control.apply_calls(), 1);

        control.set_fail_next_apply();
        clock.advance(FRAME_INTERVAL);
        let snapshot = handle.tick().unwrap();
        assert!(!snapshot.connected);
        assert_eq!(snapshot.device_state, None);
        assert_eq!(snapshot.playing_scene(LedZone::RgbHeader), None);
        assert!(snapshot.message.contains("模拟写入失败"));
        assert_eq!(snapshot.saved(LedZone::RgbHeader), Some(h1));
        assert_eq!(control.apply_calls(), 2);

        clock.advance(FRAME_INTERVAL);
        handle.tick().unwrap();
        assert_eq!(control.apply_calls(), 2, "失败后不得继续重试写入");
        let blocked = handle.apply(LedZone::Io, solid(green())).unwrap();
        assert!(blocked.confirmed.is_none() && !blocked.profile_saved);
        assert!(blocked.snapshot.message.contains("模拟写入失败"));
        assert!(!handle.initialize(true, None).unwrap().connected);
        assert_eq!(control.apply_calls(), 2, "必须显式读取后才能重新写入");
        let mut reloaded = LightingProfiles::new(path);
        assert_eq!(reloaded.reload(), None);
        assert_eq!(reloaded.get(LedZone::RgbHeader), Some(h1));

        let snapshot = handle.read(LedZone::RgbHeader).unwrap();
        assert!(snapshot.connected);
        assert_eq!(snapshot.device_state.unwrap().color, red());
        let replacement = dynamic(LightingEffect::Breathe, green(), 3);
        let outcome = handle.apply(LedZone::RgbHeader, replacement).unwrap();
        assert!(outcome.snapshot.connected);
        assert_eq!(
            outcome.snapshot.saved(LedZone::RgbHeader),
            Some(replacement)
        );

        control.set_fail_next_read();
        let snapshot = handle.read(LedZone::Io).unwrap();
        assert!(!snapshot.connected);
        assert_eq!(snapshot.playing_scene(LedZone::RgbHeader), None);
        assert!(snapshot.message.contains("模拟读取失败"));
    }

    #[test]
    fn posted_commands_do_not_block_the_ui_and_frame_failure_wakes_it() {
        use super::{PlaybackEvent, PlaybackRequest, SystemClock};
        let temp = TempDirectory::new();
        let control = FakeControl::new();
        let fake = Arc::clone(&control);
        let (events, received) = mpsc::channel();
        let runtime = PlaybackRuntime::spawn_with(
            move || FakeDevice { control: fake },
            SystemClock::default(),
            LightingProfiles::new(temp.path().join("lighting.json")),
            move |event| {
                let _ = events.send(event);
            },
        )
        .unwrap();
        let handle = runtime.handle();
        let wait = || received.recv_timeout(Duration::from_secs(3)).unwrap();
        handle
            .post(PlaybackRequest::Initialize {
                auto_start: false,
                initial_zone: Some(LedZone::Io),
            })
            .unwrap();
        assert_eq!(wait(), PlaybackEvent::Completed);
        assert_eq!(handle.snapshot().selected_zone, LedZone::Io);
        control.block_next_apply();
        handle
            .post(PlaybackRequest::Apply(
                LedZone::Io,
                dynamic(LightingEffect::Rainbow, red(), 3),
            ))
            .unwrap();
        control.wait_for_apply_entered();
        assert!(handle.snapshot().busy && received.try_recv().is_err());
        control.release_apply();
        assert_eq!(wait(), PlaybackEvent::Completed);
        control.set_fail_next_apply();
        assert_eq!(wait(), PlaybackEvent::PlaybackFailed);
        assert!(!handle.snapshot().connected);
        handle.post(PlaybackRequest::Read(LedZone::Io)).unwrap();
        assert_eq!(wait(), PlaybackEvent::Completed);
        assert!(handle.snapshot().connected);
        runtime.stop();
        assert!(handle.post(PlaybackRequest::Read(LedZone::Io)).is_err());
    }

    #[test]
    fn stop_waits_for_manual_apply_and_profile_save() {
        let temp = TempDirectory::new();
        let path = temp.path().join("lighting.json");
        let clock = ManualClock::default();
        let (runtime, handle, control) = spawn_runtime(path.clone(), clock);
        handle.initialize(false, Some(LedZone::RgbHeader)).unwrap();
        let setting = dynamic(LightingEffect::Rainbow, red(), 5);

        control.block_next_apply();
        let (done, response) = mpsc::channel();
        let apply_handle = handle.clone();
        let apply_thread = thread::spawn(move || {
            let result = apply_handle.apply(LedZone::RgbHeader, setting);
            let _ = done.send(result);
        });
        control.wait_for_apply_entered();

        let stop_thread = thread::spawn(move || runtime.stop());
        thread::sleep(Duration::from_millis(60));
        assert!(!stop_thread.is_finished(), "退出必须等待在途写入");

        control.release_apply();
        let outcome = response
            .recv_timeout(Duration::from_secs(5))
            .expect("退出前应完成在途写入")
            .unwrap();
        apply_thread.join().unwrap();
        assert!(outcome.profile_saved);
        assert_eq!(outcome.snapshot.saved(LedZone::RgbHeader), Some(setting));

        let final_snapshot = stop_thread.join().unwrap();
        assert!(!final_snapshot.connected);
        assert!(!final_snapshot.busy);
        assert_eq!(final_snapshot.playing, [None, None]);
        assert_eq!(control.max_in_flight(), 1);

        let mut reloaded = LightingProfiles::new(path);
        assert_eq!(reloaded.reload(), None);
        assert_eq!(reloaded.get(LedZone::RgbHeader), Some(setting));
    }

    #[test]
    fn partial_startup_restores_only_saved_zone_and_empty_startup_only_reads() {
        let temp = TempDirectory::new();
        let path = temp.path().join("lighting.json");
        let io = dynamic(LightingEffect::Sunset, green(), 5);
        fs::write(
            &path,
            r#"{"led-io":{"enabled":true,"effect":"Sunset","color":"00FF00","speed":5}}"#,
        )
        .unwrap();
        let clock = ManualClock::default();
        let (runtime, handle, control) = spawn_runtime(path.clone(), clock);
        let snapshot = handle.initialize(true, None).unwrap();
        assert_eq!(snapshot.selected_zone, LedZone::Io);
        assert_eq!(snapshot.saved(LedZone::RgbHeader), None);
        assert_eq!(snapshot.saved(LedZone::Io), Some(io));
        assert_eq!(control.apply_calls(), 1);
        assert_eq!(
            control.frames()[0],
            vec![(LedZone::Io, Some(sample(io.scene, 0.0)))]
        );
        runtime.stop();

        let empty = temp.path().join("empty.json");
        let clock = ManualClock::default();
        let (_runtime, handle, control) = spawn_runtime(empty, clock);
        let snapshot = handle.initialize(true, None).unwrap();
        assert_eq!(snapshot.selected_zone, LedZone::RgbHeader);
        assert!(snapshot.connected);
        assert_eq!(control.apply_calls(), 0);
        assert_eq!(control.lock().read_calls, 1);
    }

    #[test]
    fn confirmation_requires_exact_matching_states() {
        let red = red();
        let state = LedState::new(true, 1, red, true);
        assert!(
            validate_confirmation(
                &[(LedZone::RgbHeader, Some(red))],
                &[(LedZone::RgbHeader, state)]
            )
            .is_ok()
        );
        assert!(validate_confirmation(&[(LedZone::RgbHeader, Some(red))], &[]).is_err());
        assert!(
            validate_confirmation(&[(LedZone::RgbHeader, Some(red))], &[(LedZone::Io, state)])
                .is_err()
        );
        assert!(
            validate_confirmation(
                &[(LedZone::RgbHeader, Some(red))],
                &[(LedZone::RgbHeader, LedState::new(true, 1, green(), true))]
            )
            .is_err()
        );
        assert!(
            validate_confirmation(
                &[(LedZone::RgbHeader, None)],
                &[(LedZone::RgbHeader, state)]
            )
            .is_err()
        );
    }
}
