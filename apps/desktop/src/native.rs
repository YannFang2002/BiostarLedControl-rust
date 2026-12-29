use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::ViewportId;
use led_runtime::{PlaybackHandle, PlaybackRuntime};
use led_win::SingleInstance;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem};
use tray_icon::{MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::window::{Window, WindowAttributes, WindowId};

use crate::lifecycle::Lifecycle;
use crate::model::{DesktopModel, PREVIEW_INTERVAL_MS, Page, PendingAction};
use crate::{view, view::UiCommand};

const SHOW_MENU: &str = "prototype-show";
const EXIT_MENU: &str = "prototype-exit";

pub enum AppEvent {
    Show,
    Exit,
}

pub struct NativeApp {
    runtime: Option<PlaybackRuntime>,
    handle: PlaybackHandle,
    model: DesktopModel,
    proxy: EventLoopProxy<AppEvent>,
    lifecycle: Lifecycle,
    tray: Option<TrayIcon>,
    window: Option<WindowView>,
    should_window: bool,
    instance: Option<SingleInstance>,
}

impl NativeApp {
    pub fn new(
        runtime: PlaybackRuntime,
        model: DesktopModel,
        proxy: EventLoopProxy<AppEvent>,
        startup_mode: bool,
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
            should_window: !startup_mode,
            instance: Some(instance),
        }
    }

    fn ensure_tray(&mut self) -> Result<(), String> {
        if !self.lifecycle.ensure_tray() {
            return Ok(());
        }
        let menu = Menu::new();
        menu.append_items(&[
            &MenuItem::with_id(SHOW_MENU, "打开灯控", true, None),
            &MenuItem::with_id(EXIT_MENU, "退出", true, None),
        ])
        .map_err(|error| format!("无法创建托盘菜单（{error}）。"))?;
        let (rgba, width, height) = icon_pixels(32)?;
        let icon = tray_icon::Icon::from_rgba(rgba, width, height)
            .map_err(|error| format!("无法创建托盘图标（{error}）。"))?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Biostar 灯控（原型）")
            .with_icon(icon)
            .with_menu_on_left_click(false)
            .build()
            .map_err(|error| format!("无法创建托盘图标（{error}）。"))?;
        self.tray = Some(tray);
        Ok(())
    }

    fn open_window(&mut self, event_loop: &ActiveEventLoop) {
        if !self.should_window || self.window.is_some() || !self.lifecycle.open_window() {
            return;
        }
        match WindowView::create(event_loop) {
            Ok(view) => {
                view.window.request_redraw();
                self.window = Some(view);
            }
            Err(error) => {
                self.lifecycle.close_window();
                eprintln!("无法创建桌面窗口：{error}");
                self.should_window = false;
            }
        }
    }

    fn close_window(&mut self) {
        self.model.set_preview_visible(false);
        self.window = None;
        self.lifecycle.close_window();
    }

    fn show_window(&mut self, event_loop: &ActiveEventLoop) {
        if self.lifecycle.is_exiting() {
            return;
        }
        self.should_window = true;
        if let Some(view) = &self.window {
            if view.window.is_minimized().unwrap_or(false) {
                view.window.set_minimized(false);
            }
            view.window.set_visible(true);
            view.window.focus_window();
            view.window.request_redraw();
        } else {
            self.open_window(event_loop);
        }
    }

    fn request_exit(&mut self, event_loop: &ActiveEventLoop) {
        if !self.lifecycle.begin_exit() {
            return;
        }
        self.should_window = false;
        self.close_window();
        if let Some(runtime) = self.runtime.take() {
            let _ = runtime.stop();
        }
        self.tray = None;
        self.instance = None;
        event_loop.exit();
    }

    fn execute(&mut self, command: UiCommand) {
        let zone = self.model.selected_zone();
        let result = match command {
            UiCommand::SelectZone(zone) => {
                self.model.select_zone(zone);
                let _ = self.handle.read(zone);
                Ok(self.handle.snapshot())
            }
            UiCommand::Read => self.handle.read(zone),
            UiCommand::Apply => {
                if let Some(lighting) = self.model.apply_request() {
                    self.handle.apply(zone, lighting).map(|outcome| {
                        self.model
                            .remember_applied(PendingAction::Apply, outcome.snapshot);
                        self.handle.snapshot()
                    })
                } else {
                    Ok(self.handle.snapshot())
                }
            }
            UiCommand::Off => {
                if let Some(lighting) = self.model.off_request() {
                    self.handle.apply(zone, lighting).map(|outcome| {
                        self.model
                            .remember_applied(PendingAction::Off, outcome.snapshot);
                        self.handle.snapshot()
                    })
                } else {
                    Ok(self.handle.snapshot())
                }
            }
            UiCommand::Restore => {
                if let Some(lighting) = self.model.restore_request() {
                    self.handle.apply(zone, lighting).map(|outcome| {
                        self.model
                            .remember_applied(PendingAction::Restore, outcome.snapshot);
                        self.handle.snapshot()
                    })
                } else {
                    Ok(self.handle.snapshot())
                }
            }
            UiCommand::Back => {
                self.model.page = Page::Lighting;
                Ok(self.handle.snapshot())
            }
            UiCommand::Exit => {
                self.proxy.send_event(AppEvent::Exit).ok();
                return;
            }
        };
        match result {
            Ok(snapshot) => self.model.set_runtime(snapshot),
            Err(error) => {
                let mut snapshot = self.handle.snapshot();
                snapshot.message = error;
                self.model.set_runtime(snapshot);
            }
        }
        if let Some(view) = &self.window {
            view.egui_context.request_repaint();
            view.window.request_redraw();
        }
    }

    fn update_control_flow(&mut self, event_loop: &ActiveEventLoop) {
        let Some(view) = &mut self.window else {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        };
        let minimized = view.window.is_minimized().unwrap_or(false);
        self.model.set_preview_visible(!minimized);
        let now = Instant::now();
        if self.model.needs_animation() {
            let elapsed = now.saturating_duration_since(view.preview_tick);
            if elapsed >= Duration::from_millis(PREVIEW_INTERVAL_MS) {
                self.model
                    .advance_preview(elapsed.as_millis().try_into().unwrap_or(u64::MAX));
                view.preview_tick = now;
                view.window.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                view.preview_tick + Duration::from_millis(PREVIEW_INTERVAL_MS),
            ));
        } else {
            view.preview_tick = now;
            event_loop.set_control_flow(ControlFlow::Wait);
        }
        if view.egui_context.has_requested_repaint() {
            view.window.request_redraw();
        }
    }
}

impl ApplicationHandler<AppEvent> for NativeApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Err(error) = self.ensure_tray() {
            eprintln!("{error}");
            self.request_exit(event_loop);
            return;
        }
        if self.should_window {
            self.open_window(event_loop);
        }
    }

    fn window_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if self.window.as_ref().map(|view| view.window.id()) != Some(window_id) {
            return;
        }
        let close_requested = matches!(event, WindowEvent::CloseRequested);
        let destroyed = matches!(event, WindowEvent::Destroyed);
        if close_requested {
            self.should_window = false;
            self.close_window();
            return;
        }
        if destroyed {
            self.close_window();
            return;
        }
        if let Some(view) = &mut self.window {
            let _ = view.egui_state.on_window_event(&view.window, &event);
            match &event {
                WindowEvent::Resized(size) => {
                    if let (Some(width), Some(height)) =
                        (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
                    {
                        view.painter
                            .on_window_resized(ViewportId::ROOT, width, height);
                    }
                }
                WindowEvent::ScaleFactorChanged { .. } => {
                    let size = view.window.inner_size();
                    if let (Some(width), Some(height)) =
                        (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
                    {
                        view.painter
                            .on_window_resized(ViewportId::ROOT, width, height);
                    }
                }
                WindowEvent::Occluded(true) => self.model.set_preview_visible(false),
                WindowEvent::Occluded(false) => {
                    self.model
                        .set_preview_visible(!view.window.is_minimized().unwrap_or(false));
                }
                WindowEvent::RedrawRequested => {
                    if let Err(error) = view.render(&mut self.model) {
                        eprintln!("绘制窗口失败：{error}");
                    }
                }
                _ => {}
            }
        }
        let commands: Vec<_> = self
            .window
            .as_ref()
            .map(|view| view.commands.clone())
            .unwrap_or_default();
        if let Some(view) = &mut self.window {
            view.commands.clear();
        }
        for command in commands {
            self.execute(command);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::Show => self.show_window(event_loop),
            AppEvent::Exit => self.request_exit(event_loop),
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.update_control_flow(event_loop);
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(runtime) = self.runtime.take() {
            let _ = runtime.stop();
        }
        self.tray = None;
        self.instance = None;
        self.window = None;
    }
}

struct WindowView {
    window: Arc<Window>,
    egui_context: egui::Context,
    egui_state: egui_winit::State,
    painter: egui_wgpu::winit::Painter,
    assets: view::VisualAssets,
    commands: Vec<UiCommand>,
    preview_tick: Instant,
}

impl WindowView {
    fn create(event_loop: &ActiveEventLoop) -> Result<Self, String> {
        let (icon_rgba, width, height) = icon_pixels(64)?;
        let icon = winit::window::Icon::from_rgba(icon_rgba, width, height)
            .map_err(|error| format!("无法创建窗口图标（{error}）。"))?;
        let attributes = WindowAttributes::default()
            .with_title("Biostar 灯控 · 原型")
            .with_inner_size(LogicalSize::new(1090.0, 812.0))
            .with_min_inner_size(LogicalSize::new(900.0, 606.0))
            .with_window_icon(Some(icon));
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .map_err(|error| error.to_string())?,
        );
        let egui_context = egui::Context::default();
        view::install_style(&egui_context, load_chinese_font());
        let assets = view::load_icon(&egui_context);
        let mut painter = pollster::block_on(egui_wgpu::winit::Painter::new(
            egui_context.clone(),
            egui_wgpu::WgpuConfiguration::default(),
            1,
            None,
            false,
            true,
        ));
        pollster::block_on(painter.set_window(ViewportId::ROOT, Some(window.clone())))
            .map_err(|error| error.to_string())?;
        let egui_state = egui_winit::State::new(
            egui_context.clone(),
            ViewportId::ROOT,
            window.as_ref(),
            None,
            None,
            Some(8192),
        );
        Ok(Self {
            window,
            egui_context,
            egui_state,
            painter,
            assets,
            commands: Vec::new(),
            preview_tick: Instant::now(),
        })
    }

    fn render(&mut self, model: &mut DesktopModel) -> Result<(), String> {
        if self.window.inner_size().width == 0 || self.window.inner_size().height == 0 {
            return Ok(());
        }
        let raw_input = self.egui_state.take_egui_input(&self.window);
        let full_output = self.egui_context.run(raw_input, |context| {
            self.commands = view::show(context, model, &self.assets);
        });
        self.egui_state
            .handle_platform_output(&self.window, full_output.platform_output);
        let pixels_per_point = full_output.pixels_per_point;
        let primitives = self
            .egui_context
            .tessellate(full_output.shapes, pixels_per_point);
        self.painter.paint_and_update_textures(
            ViewportId::ROOT,
            pixels_per_point,
            [17.0 / 255.0, 15.0 / 255.0, 25.0 / 255.0, 1.0],
            &primitives,
            &full_output.textures_delta,
            Vec::new(),
        );
        Ok(())
    }
}

pub fn install_tray_handlers(proxy: EventLoopProxy<AppEvent>) {
    let tray_proxy = proxy.clone();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: tray_icon::MouseButtonState::Up,
            ..
        } = event
        {
            let _ = tray_proxy.send_event(AppEvent::Show);
        }
    }));
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if MenuId::new(EXIT_MENU) == event.id {
            let _ = proxy.send_event(AppEvent::Exit);
        } else if MenuId::new(SHOW_MENU) == event.id {
            let _ = proxy.send_event(AppEvent::Show);
        }
    }));
}

fn icon_pixels(size: u32) -> Result<(Vec<u8>, u32, u32), String> {
    let bytes = include_bytes!("../../../assets/BiostarLedControl.ico");
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Ico)
        .map_err(|error| format!("无法解码应用图标（{error}）。"))?
        .resize_exact(size, size, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    Ok((image.into_raw(), size, size))
}

fn load_chinese_font() -> Option<Vec<u8>> {
    let fonts = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
        .join("Fonts");
    ["msyh.ttc", "msyh.ttf", "simhei.ttf"]
        .into_iter()
        .find_map(|name| std::fs::read(fonts.join(name)).ok())
}
