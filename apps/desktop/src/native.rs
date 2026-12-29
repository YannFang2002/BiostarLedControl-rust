use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use egui::ViewportId;
use egui_winit::accesskit_winit;
use led_runtime::{PlaybackEvent, PlaybackHandle, PlaybackRequest, PlaybackRuntime};
use led_win::{
    SingleInstance, StartupState,
    tray::{Action, Tray},
};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::window::{Window, WindowAttributes, WindowId};

use crate::lifecycle::Lifecycle;
use crate::model::{DesktopModel, PREVIEW_INTERVAL_MS, Page};
use crate::renderer::Painter;
use crate::settings::{self, Operation};
use crate::{view, view::UiCommand};

pub enum AppEvent {
    Show,
    Exit,
    Playback(PlaybackEvent),
    Startup(Result<StartupState, String>),
    Access(accesskit_winit::Event),
    #[cfg(feature = "simulation-only")]
    Check(String),
}

impl From<accesskit_winit::Event> for AppEvent {
    fn from(event: accesskit_winit::Event) -> Self {
        Self::Access(event)
    }
}

pub struct NativeApp {
    runtime: Option<PlaybackRuntime>,
    handle: PlaybackHandle,
    model: DesktopModel,
    proxy: EventLoopProxy<AppEvent>,
    lifecycle: Lifecycle,
    tray: Option<Tray>,
    window: Option<WindowView>,
    should_window: bool,
    instance: Option<SingleInstance>,
    initialize: Option<PlaybackRequest>,
    restoring: bool,
    startup_worker: Option<JoinHandle<()>>,
    error: Option<String>,
}

impl NativeApp {
    pub fn new(
        runtime: PlaybackRuntime,
        model: DesktopModel,
        proxy: EventLoopProxy<AppEvent>,
        initialize: PlaybackRequest,
        instance: SingleInstance,
    ) -> Self {
        let handle = runtime.handle();
        Self {
            runtime: Some(runtime),
            handle,
            model,
            proxy,
            lifecycle: Lifecycle::default(),
            tray: None,
            window: None,
            should_window: !matches!(
                initialize,
                PlaybackRequest::Initialize {
                    auto_start: true,
                    ..
                }
            ),
            instance: Some(instance),
            initialize: Some(initialize),
            restoring: false,
            startup_worker: None,
            error: None,
        }
    }

    pub fn outcome(self) -> Result<(), String> {
        self.error.map_or(Ok(()), Err)
    }

    fn ensure_tray(&mut self) -> Result<(), String> {
        if !self.lifecycle.ensure_tray() {
            return Ok(());
        }
        let proxy = self.proxy.clone();
        self.tray = Some(Tray::new(title(self.model.simulation), move |action| {
            let _ = proxy.send_event(match action {
                Action::Show => AppEvent::Show,
                Action::Exit => AppEvent::Exit,
            });
        })?);
        // Never restore hardware before there is a usable way to stop playback.
        if let Some(request) = self.initialize.take() {
            #[cfg(feature = "simulation-only")]
            crate::qa::start(self.proxy.clone());
            self.handle.post(request)?;
        }
        Ok(())
    }

    fn open_window(&mut self, event_loop: &ActiveEventLoop) {
        if !self.should_window || self.window.is_some() || !self.lifecycle.open_window() {
            return;
        }
        match WindowView::create(event_loop, self.proxy.clone(), self.model.simulation) {
            Ok(view) => {
                view.window.request_redraw();
                self.window = Some(view);
            }
            Err(error) => {
                self.lifecycle.close_window();
                self.should_window = false;
                if let Some(tray) = &self.tray {
                    tray.warning(&format!("无法打开灯控窗口。{error}"));
                }
            }
        }
    }

    fn close_window(&mut self) {
        self.model.settings.confirm_move = false;
        self.model.set_preview_visible(false);
        self.should_window = false;
        self.window = None;
        self.lifecycle.close_window();
    }

    fn show_window(&mut self, event_loop: &ActiveEventLoop) {
        if self.lifecycle.is_exiting() {
            return;
        }
        self.should_window = true;
        if let Some(view) = &mut self.window {
            view.occluded = false;
            view.window.set_minimized(false);
            view.window.set_visible(true);
            view.window.focus_window();
            view.window.request_redraw();
        } else {
            self.open_window(event_loop);
        }
    }

    fn shutdown(&mut self) {
        if !self.lifecycle.begin_exit() {
            return;
        }
        self.close_window();
        if let Some(runtime) = self.runtime.take() {
            runtime.stop();
        }
        if let Some(worker) = self.startup_worker.take() {
            let _ = worker.join();
        }
        self.tray = None;
        self.instance = None;
    }

    fn settings_request(&mut self, operation: Operation) {
        if self.model.simulation || !self.model.settings.begin(operation) {
            return;
        }
        let proxy = self.proxy.clone();
        match thread::Builder::new()
            .name("biostar-led-login".into())
            .spawn(move || {
                let _ = proxy.send_event(AppEvent::Startup(settings::execute(operation)));
            }) {
            Ok(join) => self.startup_worker = Some(join),
            Err(error) => self
                .model
                .settings
                .finish(Err(format!("无法访问任务计划程序（{error}）。"))),
        }
    }

    fn execute(&mut self, command: UiCommand) {
        let zone = self.model.selected_zone();
        let apply = |lighting| PlaybackRequest::Apply(zone, lighting);
        let request = match command {
            UiCommand::Settings => {
                self.model.page = Page::Settings;
                self.settings_request(Operation::Read);
                None
            }
            UiCommand::Startup(op) => {
                self.settings_request(op);
                None
            }
            UiCommand::Back => {
                self.model.page = Page::Lighting;
                self.model.settings.confirm_move = false;
                None
            }
            UiCommand::Exit => {
                let _ = self.proxy.send_event(AppEvent::Exit);
                return;
            }
            _ if !self.model.can_read() => None,
            UiCommand::SelectZone(target) => {
                self.model.page = Page::Lighting;
                self.model.settings.confirm_move = false;
                (zone != target || !self.model.runtime.connected)
                    .then_some(PlaybackRequest::Read(target))
            }
            UiCommand::Read => Some(PlaybackRequest::Read(zone)),
            UiCommand::Apply => self.model.apply_request().map(apply),
            UiCommand::Off => self.model.off_request().map(apply),
            UiCommand::Restore => self.model.restore_request().map(apply),
        };
        if let Some(request) = request {
            self.model.begin(request);
            self.restoring = command == UiCommand::Restore;
            if let Err(error) = self.handle.post(request) {
                self.restoring = false;
                self.model.runtime.message = error;
                self.model.runtime.connected = false;
                self.model.runtime.busy = false;
                self.model.runtime.playing = [None, None];
            }
        }
        self.redraw();
    }

    fn redraw(&self) {
        if let Some(view) = &self.window {
            view.window.request_redraw();
        }
    }

    #[cfg(feature = "simulation-only")]
    fn check(&mut self, command: &str) {
        use led_core::LedZone;
        let label = match command {
            "minimum" | "100" | "125" | "150" | "200" => {
                if let Some(view) = &self.window {
                    let native = view.window.scale_factor();
                    let factor = command
                        .parse::<f64>()
                        .map_or(native, |percent| percent / 100.0);
                    view.egui_context.set_zoom_factor((factor / native) as f32);
                    let (w, h) = if command == "minimum" {
                        (900.0, 606.0)
                    } else {
                        (1090.0, 812.0)
                    };
                    let _ = view.window.request_inner_size(LogicalSize::new(
                        w * factor / native,
                        h * factor / native,
                    ));
                    view.window.request_redraw();
                }
                "resized"
            }
            "hide" => {
                self.close_window();
                "closed"
            }
            "status" => "status",
            "capture" => {
                if let Some(view) = &mut self.window {
                    view.painter.capture = true;
                    view.window.request_redraw();
                    return;
                }
                "no-window"
            }
            "settings" => {
                self.execute(UiCommand::Settings);
                "settings"
            }
            "failure" => {
                crate::qa::fail_next();
                "failure"
            }
            "read" | "off" | "apply" | "io" | "h1" => {
                if !self.model.can_read()
                    || (matches!(command, "apply" | "off") && !self.model.can_write())
                {
                    "blocked"
                } else {
                    self.execute(match command {
                        "read" => UiCommand::Read,
                        "off" => UiCommand::Off,
                        "apply" => UiCommand::Apply,
                        "io" => UiCommand::SelectZone(LedZone::Io),
                        _ => UiCommand::SelectZone(LedZone::RgbHeader),
                    });
                    return;
                }
            }
            _ => "invalid",
        };
        crate::qa::report(label, &self.model);
    }

    fn playback_event(&mut self, event: PlaybackEvent) {
        let snapshot = self.handle.snapshot();
        if event == PlaybackEvent::Completed {
            self.model
                .finish(snapshot, std::mem::take(&mut self.restoring));
            #[cfg(feature = "simulation-only")]
            crate::qa::report("ready", &self.model);
        } else if !self.model.runtime.busy {
            self.model.set_runtime(snapshot);
        } else {
            // A queued manual request will report the definitive status on completion.
            return;
        }
        if !self.model.simulation && self.model.board.is_none() {
            let info = led_win::BoardDiagnostics::read();
            self.model.board = Some((info.model, info.bios_version));
        }
        if self.window.as_ref().is_none_or(|view| !view.visible())
            && let Some(tray) = &self.tray
        {
            let state = &self.model.runtime;
            if !state.connected {
                tray.warning(&state.message);
            } else if let Some(warning) = &state.profile_warning {
                tray.warning(warning);
            }
        }
        self.redraw();
    }

    fn update_control_flow(&mut self, event_loop: &ActiveEventLoop) {
        let Some(view) = &mut self.window else {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        };
        let visible = view.visible();
        self.model.set_preview_visible(visible);
        let now = Instant::now();
        let mut next = None;
        if self.model.needs_animation() {
            let elapsed = now.saturating_duration_since(view.preview_tick);
            if elapsed >= Duration::from_millis(PREVIEW_INTERVAL_MS) {
                self.model
                    .advance_preview(elapsed.as_millis().try_into().unwrap_or(u64::MAX));
                view.preview_tick = now;
                view.window.request_redraw();
            }
            next = Some(view.preview_tick + Duration::from_millis(PREVIEW_INTERVAL_MS));
        } else {
            view.preview_tick = now;
        }
        if visible && let Some(at) = view.repaint_at {
            if at <= now {
                view.repaint_at = None;
                view.window.request_redraw();
            } else {
                next = Some(next.map_or(at, |timer| timer.min(at)));
            }
        }
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

fn title(simulation: bool) -> &'static str {
    if simulation {
        "Biostar 灯控 · 模拟设备"
    } else {
        "Biostar 灯控"
    }
}

impl ApplicationHandler<AppEvent> for NativeApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Err(error) = self.ensure_tray() {
            self.error = Some(error);
            self.shutdown();
            event_loop.exit();
            return;
        }
        self.open_window(event_loop);
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(view) = self.window.as_mut().filter(|v| v.window.id() == id) else {
            return;
        };
        if matches!(event, WindowEvent::CloseRequested | WindowEvent::Destroyed) {
            self.close_window();
            return;
        }
        let response = view.egui_state.on_window_event(&view.window, &event);
        // egui-winit marks the redraw event itself as repaintable. Echoing it back to
        // winit keeps the GPU drawing forever, including static and minimized windows.
        if response.repaint && !matches!(event, WindowEvent::RedrawRequested) {
            view.window.request_redraw();
        }
        match event {
            WindowEvent::Occluded(occluded) => {
                view.occluded = occluded;
                if !occluded {
                    view.window.request_redraw();
                }
            }
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Resized(_) => {
                view.window.request_redraw()
            }
            WindowEvent::RedrawRequested if view.visible() => match view.render(&mut self.model) {
                Ok(commands) => {
                    for command in commands {
                        self.execute(command);
                    }
                }
                Err(error) => {
                    self.close_window();
                    if let Some(tray) = &self.tray {
                        tray.warning(&format!("绘制失败，请重新打开窗口。{error}"));
                    }
                }
            },
            _ => {}
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        if self.lifecycle.is_exiting() {
            return;
        }
        match event {
            AppEvent::Show => self.show_window(event_loop),
            #[cfg(feature = "simulation-only")]
            AppEvent::Check(command) => self.check(&command),
            AppEvent::Exit => {
                self.shutdown();
                event_loop.exit();
            }
            AppEvent::Playback(event) => self.playback_event(event),
            AppEvent::Startup(result) => {
                if let Some(worker) = self.startup_worker.take() {
                    let _ = worker.join();
                }
                if self.window.as_ref().is_none_or(|view| !view.visible())
                    && let Err(message) = &result
                    && let Some(tray) = &self.tray
                {
                    tray.warning(message);
                }
                self.model.settings.finish(result);
                self.redraw();
            }
            AppEvent::Access(event) => {
                if let Some(view) = self
                    .window
                    .as_mut()
                    .filter(|view| view.window.id() == event.window_id)
                {
                    match event.window_event {
                        accesskit_winit::WindowEvent::InitialTreeRequested => {
                            view.egui_context.enable_accesskit()
                        }
                        accesskit_winit::WindowEvent::ActionRequested(request) => {
                            view.egui_state.on_accesskit_action_request(request)
                        }
                        accesskit_winit::WindowEvent::AccessibilityDeactivated => {
                            view.egui_context.disable_accesskit()
                        }
                    }
                    view.window.request_redraw();
                }
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.update_control_flow(event_loop);
    }
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.shutdown();
    }
}

struct WindowView {
    // Drop the painter and accessibility adapter before the HWND they use.
    painter: Painter,
    egui_state: egui_winit::State,
    egui_context: egui::Context,
    assets: view::VisualAssets,
    preview_tick: Instant,
    repaint_at: Option<Instant>,
    occluded: bool,
    #[cfg(feature = "simulation-only")]
    first_frame: bool,
    window: Window,
}

impl WindowView {
    fn create(
        event_loop: &ActiveEventLoop,
        proxy: EventLoopProxy<AppEvent>,
        simulation: bool,
    ) -> Result<Self, String> {
        let (icon_rgba, width, height) = icon_pixels(64)?;
        let icon =
            winit::window::Icon::from_rgba(icon_rgba, width, height).map_err(|e| e.to_string())?;
        let attributes = WindowAttributes::default()
            .with_title(title(simulation))
            .with_inner_size(LogicalSize::new(1090.0, 812.0))
            .with_min_inner_size(LogicalSize::new(900.0, 606.0))
            .with_visible(false)
            .with_window_icon(Some(icon));
        let window = event_loop
            .create_window(attributes)
            .map_err(|e| e.to_string())?;
        let painter = Painter::new(&window)?;
        let egui_context = egui::Context::default();
        view::install_style(&egui_context, led_win::system_chinese_font());
        let assets = view::load_icon(&egui_context);
        let mut egui_state = egui_winit::State::new(
            egui_context.clone(),
            ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(8192),
        );
        egui_state.init_accesskit(&window, proxy);
        window.set_visible(true);
        Ok(Self {
            painter,
            window,
            egui_context,
            egui_state,
            assets,
            preview_tick: Instant::now(),
            repaint_at: None,
            occluded: false,
            #[cfg(feature = "simulation-only")]
            first_frame: true,
        })
    }

    fn visible(&self) -> bool {
        let size = self.window.inner_size();
        !self.occluded
            && !self.window.is_minimized().unwrap_or(false)
            && size.width > 0
            && size.height > 0
    }

    fn render(&mut self, model: &mut DesktopModel) -> Result<Vec<UiCommand>, String> {
        let input = self.egui_state.take_egui_input(&self.window);
        let mut commands = Vec::new();
        let output = self.egui_context.run(input, |ctx| {
            commands = view::show(ctx, model, &self.assets);
        });
        let (frame, platform, viewports) = egui_directx11::split_output(output);
        self.egui_state
            .handle_platform_output(&self.window, platform);
        self.repaint_at = viewports
            .get(&ViewportId::ROOT)
            .and_then(|vp| Instant::now().checked_add(vp.repaint_delay));
        self.painter
            .paint(&self.window, &self.egui_context, frame)?;
        #[cfg(feature = "simulation-only")]
        {
            crate::qa::count_paint();
            if std::mem::take(&mut self.first_frame) {
                crate::qa::report("shown", model);
            }
        }
        Ok(commands)
    }
}

fn icon_pixels(size: u32) -> Result<(Vec<u8>, u32, u32), String> {
    let bytes = include_bytes!("../../../assets/BiostarLedControl.ico");
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Ico)
        .map_err(|error| format!("无法解码应用图标（{error}）。"))?
        .resize_exact(size, size, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    Ok((image.into_raw(), size, size))
}
