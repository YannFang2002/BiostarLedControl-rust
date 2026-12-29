use egui::{
    Align, Align2, Button, Color32, ColorImage, ComboBox, CornerRadius, FontId, Frame, Layout,
    Margin, Mesh, Pos2, Rect, RichText, ScrollArea, Sense, SidePanel, Slider, Stroke, TextEdit,
    TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo, WidgetType,
};
use led_core::{LedZone, RgbColor, effects, get_option};

use crate::model::{DesktopModel, Hsv, PRESETS, Page};
use crate::settings::Operation;

const WINDOW: Color32 = Color32::from_rgb(19, 18, 26);
const SIDEBAR: Color32 = Color32::from_rgb(25, 23, 33);
const CARD: Color32 = Color32::from_rgb(29, 27, 39);
const LINE: Color32 = Color32::from_rgb(57, 52, 69);
const TEXT: Color32 = Color32::from_rgb(240, 234, 250);
const MUTED: Color32 = Color32::from_rgb(176, 170, 189);
const ACCENT: Color32 = Color32::from_rgb(181, 148, 255);
const PRIMARY: Color32 = Color32::from_rgb(121, 81, 213);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiCommand {
    SelectZone(LedZone),
    Read,
    Apply,
    Off,
    Restore,
    Settings,
    Startup(Operation),
    Exit,
    Back,
}

pub struct VisualAssets {
    pub icon: TextureHandle,
}

pub fn install_style(context: &egui::Context, font: Option<&'static [u8]>) {
    let mut fonts = egui::FontDefinitions::default();
    if let Some(bytes) = font {
        let mut data = egui::FontData::from_static(bytes);
        data.index = 0;
        fonts
            .font_data
            .insert("windows-cjk".to_owned(), std::sync::Arc::new(data));
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "windows-cjk".to_owned());
    }
    context.set_fonts(fonts);

    let mut style = (*context.style()).clone();
    style.spacing.item_spacing = Vec2::new(10.0, 9.0);
    style.spacing.button_padding = Vec2::new(12.0, 8.0);
    style.visuals = egui::Visuals::dark();
    for widget in [
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
    ] {
        widget.corner_radius = CornerRadius::same(7);
    }
    style.visuals.panel_fill = WINDOW;
    style.visuals.window_fill = CARD;
    style.visuals.extreme_bg_color = Color32::from_rgb(20, 17, 30);
    style.visuals.faint_bg_color = Color32::from_rgb(34, 29, 48);
    style.visuals.selection.bg_fill = Color32::from_rgb(52, 42, 72);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(41, 38, 54);
    style.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(37, 31, 53);
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(54, 44, 78);
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(54, 44, 78);
    style.visuals.widgets.active.bg_fill = PRIMARY;
    style.visuals.widgets.active.weak_bg_fill = PRIMARY;
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    style
        .text_styles
        .get_mut(&egui::TextStyle::Body)
        .expect("body style")
        .size = 14.0;
    style
        .text_styles
        .get_mut(&egui::TextStyle::Button)
        .expect("button style")
        .size = 14.0;
    context.set_style(style);
}

pub fn load_icon(context: &egui::Context) -> VisualAssets {
    let bytes = include_bytes!("../../../assets/BiostarLedControl.ico");
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Ico)
        .expect("the bundled application icon is valid")
        .resize_exact(64, 64, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let image = ColorImage::from_rgba_unmultiplied([64, 64], image.as_raw());
    VisualAssets {
        icon: context.load_texture("application-icon", image, TextureOptions::LINEAR),
    }
}

pub fn show(
    context: &egui::Context,
    model: &mut DesktopModel,
    assets: &VisualAssets,
) -> Vec<UiCommand> {
    let mut commands = Vec::new();
    // Consume shortcuts before egui turns Enter into a click on the focused button.
    // Ignore auto-repeat, including while a previous hardware operation is in flight.
    if model.page == Page::Lighting {
        let mut apply = false;
        let mut read = false;
        context.input_mut(|input| {
            input.events.retain(|event| {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    repeat,
                    ..
                } = event
                {
                    if *key == egui::Key::Enter && modifiers.ctrl {
                        apply |= !repeat && !modifiers.alt && !modifiers.shift;
                        return false;
                    }
                    if *key == egui::Key::F5 && modifiers.is_none() {
                        read |= !repeat;
                        return false;
                    }
                }
                true
            })
        });
        if read && model.can_read() {
            commands.push(UiCommand::Read);
        } else if apply && model.can_apply() {
            commands.push(UiCommand::Apply);
        }
    }
    let compact = context.screen_rect().height() < 755.0;
    SidePanel::left("zone-sidebar")
        .exact_width(221.0)
        .frame(
            Frame::new()
                .fill(SIDEBAR)
                .stroke(Stroke::new(1.0_f32, LINE))
                .inner_margin(Margin::same(18)),
        )
        .show(context, |ui| sidebar(ui, model, assets, &mut commands));

    if model.page == Page::Lighting {
        egui::TopBottomPanel::bottom("lighting-actions")
            .exact_height(if compact { 58.0 } else { 72.0 })
            .frame(
                Frame::new()
                    .fill(SIDEBAR)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .inner_margin(Margin::symmetric(
                        if compact { 15 } else { 24 },
                        if compact { 4 } else { 11 },
                    )),
            )
            .show(context, |ui| action_bar(ui, model, &mut commands));
    }

    egui::CentralPanel::default()
        .frame(
            Frame::new()
                .fill(WINDOW)
                .inner_margin(Margin::same(if compact { 14 } else { 26 })),
        )
        .show(context, |ui| match model.page {
            Page::Lighting => lighting_page(ui, model, compact),
            Page::Settings => settings_page(ui, model, &mut commands),
        });
    commands
}

fn sidebar(
    ui: &mut Ui,
    model: &mut DesktopModel,
    assets: &VisualAssets,
    commands: &mut Vec<UiCommand>,
) {
    ui.horizontal(|ui| {
        ui.image((assets.icon.id(), Vec2::splat(42.0)));
        ui.vertical(|ui| {
            ui.label(RichText::new("Biostar 灯控").strong().size(16.0));
            ui.label(
                RichText::new(if model.simulation {
                    "模拟设备"
                } else {
                    "BIOSTAR B650"
                })
                .color(MUTED)
                .size(11.0),
            );
        });
    });
    ui.add_space(32.0);
    ui.label(RichText::new("灯区").color(MUTED).strong().size(12.0));
    for zone in LedZone::ALL {
        let selected = model.selected_zone() == zone && model.page == Page::Lighting;
        let label = format!("{}\n{}", zone.name(), zone.id().to_uppercase());
        let response = ui.add_enabled(
            model.can_read(),
            Button::new(RichText::new(label).strong().color(if selected {
                Color32::WHITE
            } else {
                TEXT
            }))
            .min_size(Vec2::new(ui.available_width(), 55.0))
            .corner_radius(8)
            .selected(selected),
        );
        if response.clicked() {
            commands.push(UiCommand::SelectZone(zone));
        }
    }
    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        card(ui, |ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), 123.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.label(
                        RichText::new(if model.runtime.busy {
                            "正在连接"
                        } else if model.runtime.connected {
                            "已连接"
                        } else {
                            "未连接"
                        })
                        .color(MUTED)
                        .size(12.0),
                    );
                    let (name, detail) = if model.simulation {
                        ("内存模拟器", "不访问主板".to_owned())
                    } else if let Some((name, bios)) = &model.board {
                        (name.as_str(), format!("BIOS {bios} · PawnIO"))
                    } else {
                        ("检测主板中…", "PawnIO".to_owned())
                    };
                    ui.label(RichText::new(name).strong());
                    ui.label(RichText::new(detail).color(MUTED).size(12.0));
                    ui.add_space(5.0);
                    if ui
                        .add_enabled(
                            model.can_read(),
                            Button::new("读取灯区状态")
                                .min_size(Vec2::new(ui.available_width(), 34.0)),
                        )
                        .clicked()
                    {
                        commands.push(UiCommand::Read);
                    }
                },
            );
        });
        ui.add_space(8.0);
        if ui
            .add_sized(
                [ui.available_width(), 38.0],
                Button::new(if model.page == Page::Settings {
                    "返回灯光控制"
                } else {
                    "设置"
                }),
            )
            .clicked()
        {
            if model.page == Page::Settings {
                commands.push(UiCommand::Back);
            } else {
                commands.push(UiCommand::Settings);
            }
        }
    });
}

fn lighting_page(ui: &mut Ui, model: &mut DesktopModel, compact: bool) {
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if compact {
                ui.spacing_mut().item_spacing.y = 5.0;
            }
            ui.horizontal(|ui| {
                if compact {
                    ui.label(RichText::new("灯光控制").size(24.0).strong());
                    ui.label(RichText::new(model.selected_zone().name()).color(MUTED));
                } else {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("灯光控制").size(32.0).strong());
                        ui.label(RichText::new(model.selected_zone().name()).color(MUTED));
                    });
                }
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let connected = model.runtime.connected;
                    let status = match (model.runtime.busy, connected, model.simulation) {
                        (true, _, _) => "连接中",
                        (false, false, _) => "连接或操作失败",
                        (false, true, true) => "已连接 · 模拟设备",
                        (false, true, false) => "已连接 · PawnIO",
                    };
                    Frame::new()
                        .fill(Color32::from_rgb(38, 29, 54))
                        .stroke(Stroke::new(1.0_f32, LINE))
                        .corner_radius(15)
                        .inner_margin(Margin::symmetric(12, 7))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("●  {status}"))
                                    .color(if connected {
                                        Color32::from_rgb(130, 218, 188)
                                    } else {
                                        Color32::from_rgb(255, 139, 139)
                                    })
                                    .size(12.0)
                                    .strong(),
                            );
                        });
                });
            });
            ui.add_space(if compact { 3.0 } else { 12.0 });
            effect_card(ui, model);
            ui.add_space(if compact { 3.0 } else { 12.0 });

            let height = if compact {
                (ui.ctx().screen_rect().height() - 511.0).clamp(90.0, 157.0)
            } else {
                157.0
            };
            ui.columns(2, |columns| {
                preview_card(
                    &mut columns[0],
                    model,
                    height + if compact { 91.0 } else { 107.0 },
                );
                color_card(&mut columns[1], model, height);
            });
            ui.add_space(if compact { 3.0 } else { 15.0 });
            Frame::new()
                .fill(CARD)
                .stroke(Stroke::new(1.0_f32, LINE))
                .corner_radius(11)
                .inner_margin(Margin::symmetric(16, if compact { 6 } else { 10 }))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(RichText::new(model.status()).strong());
                    if !model.runtime.message.is_empty() {
                        let tint = if model.runtime.connected || model.runtime.busy {
                            MUTED
                        } else {
                            Color32::from_rgb(255, 155, 155)
                        };
                        ui.label(RichText::new(&model.runtime.message).color(tint).size(12.0));
                    }
                });
            if let Some(warning) = &model.runtime.profile_warning {
                ui.label(
                    RichText::new(warning)
                        .color(Color32::from_rgb(255, 190, 110))
                        .size(12.0),
                );
            }
        });
}

fn action_bar(ui: &mut Ui, model: &mut DesktopModel, commands: &mut Vec<UiCommand>) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(model.draft_message()).color(MUTED).size(13.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_enabled(
                    model.can_apply(),
                    Button::new(RichText::new("应用灯效").strong().color(WINDOW))
                        .fill(ACCENT)
                        .min_size(Vec2::new(108.0, 42.0)),
                )
                .on_hover_text("Ctrl+Enter")
                .clicked()
            {
                commands.push(UiCommand::Apply);
            }
            if ui
                .add_enabled(
                    model.can_write(),
                    Button::new("关灯").min_size(Vec2::new(66.0, 42.0)),
                )
                .clicked()
            {
                commands.push(UiCommand::Off);
            }
            if ui
                .add_enabled(
                    model.can_restore(),
                    Button::new("恢复上次设置").min_size(Vec2::new(108.0, 42.0)),
                )
                .clicked()
            {
                commands.push(UiCommand::Restore);
            }
        });
    });
}

fn effect_card(ui: &mut Ui, model: &mut DesktopModel) {
    card(ui, |ui| {
        let selection_width = (ui.available_width() - 244.0).max(140.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let label = ui.label(RichText::new("灯效").strong());
                    let mut selected = model.draft().effect;
                    ComboBox::from_id_salt("effect-picker")
                        .selected_text(get_option(selected).name)
                        .width(selection_width)
                        .height(320.0)
                        .show_ui(ui, |ui| {
                            for option in effects() {
                                ui.selectable_value(&mut selected, option.effect, option.name);
                            }
                        })
                        .response
                        .labelled_by(label.id);
                    if selected != model.draft().effect {
                        model.edit(|draft| draft.effect = selected);
                    }
                });
                ui.label(
                    RichText::new(get_option(model.draft().effect).description)
                        .color(MUTED)
                        .size(12.0),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(174.0, 58.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        if model.draft().effect == led_core::LightingEffect::Solid {
                            ui.disable();
                        }
                        let label = ui.label(
                            RichText::new(format!("速度  {}/5", model.draft().speed))
                                .color(MUTED)
                                .size(12.0),
                        );
                        let mut speed = model.draft().speed;
                        ui.spacing_mut().slider_width = 168.0;
                        if ui
                            .add(
                                Slider::new(&mut speed, 1..=5)
                                    .integer()
                                    .show_value(false)
                                    .trailing_fill(true),
                            )
                            .labelled_by(label.id)
                            .changed()
                        {
                            model.edit(|draft| draft.speed = speed);
                        }
                    },
                );
            });
        });
    });
}

fn preview_card(ui: &mut Ui, model: &mut DesktopModel, height: f32) {
    card(ui, |ui| {
        ui.label(RichText::new("灯光预览").strong().size(17.0));
        let color = model.preview_frame();
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(12), Color32::from_rgb(20, 17, 30));

        let center = rect.center();
        let mut glow = Mesh::default();
        for ring in 0..=12 {
            let r = ring as f32 / 12.0;
            let mix = |bg: f32, channel: u8| {
                (bg + (f32::from(channel) - bg) * (1.0 - r).powi(2) * 0.58).round() as u8
            };
            let tint = Color32::from_rgb(
                mix(20.0, color.red),
                mix(17.0, color.green),
                mix(30.0, color.blue),
            );
            for j in 0..=48 {
                let angle = std::f32::consts::TAU * j as f32 / 48.0;
                let point = center
                    + Vec2::new(rect.width() * angle.cos(), rect.height() * angle.sin()) * r * 0.49;
                glow.colored_vertex(point, tint);
                if j > 0 && ring > 0 {
                    let i = ring * 49 + j;
                    glow.add_triangle(i - 50, i - 49, i);
                    glow.add_triangle(i - 50, i, i - 1);
                }
            }
        }
        painter.add(glow);
        let bar = Rect::from_center_size(center, Vec2::new((rect.width() - 42.0).max(80.0), 38.0));
        painter.rect_filled(bar, CornerRadius::same(10), Color32::from_rgb(25, 21, 36));
        painter.rect_stroke(
            bar,
            CornerRadius::same(10),
            Stroke::new(1.0_f32, Color32::from_rgb(107, 84, 137)),
            egui::StrokeKind::Inside,
        );
        let light = Rect::from_center_size(center, Vec2::new((bar.width() - 28.0).max(40.0), 12.0));
        painter.rect_filled(
            light.expand(8.0),
            CornerRadius::same(10),
            with_alpha(color, 75),
        );
        painter.rect_filled(light, CornerRadius::same(6), rgb(color));
        painter.rect_filled(
            light.shrink2(Vec2::new(5.0, 4.5)),
            CornerRadius::same(2),
            Color32::from_white_alpha(160),
        );
        painter.text(
            Pos2::new(center.x, rect.bottom() - 15.0),
            Align2::CENTER_CENTER,
            get_option(model.draft().effect).name,
            FontId::proportional(12.0),
            Color32::from_rgb(210, 199, 227),
        );
        ui.horizontal(|ui| {
            ui.label(RichText::new("预览颜色").color(MUTED));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("#{}", color.to_hex())).monospace());
                swatch(ui, color, 15.0);
            });
        });
    });
}

fn color_card(ui: &mut Ui, model: &mut DesktopModel, height: f32) {
    card(ui, |ui| {
        ui.label(RichText::new("选择颜色").strong().size(17.0));
        let enabled = model.draft().uses_color();
        ui.add_enabled_ui(enabled, |ui| {
            let hue = model.draft().hsv.hue;

            let (rect, response) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), height),
                Sense::click_and_drag(),
            );
            // Sample the same HSV conversion as the picker. Two diagonally split
            // triangles interpolate the wrong color almost everywhere in the panel.
            let mut mesh = Mesh::default();
            const GRID: u32 = 24;
            for row in 0..=GRID {
                for col in 0..=GRID {
                    let x = f64::from(col) / f64::from(GRID);
                    let y = f64::from(row) / f64::from(GRID);
                    mesh.colored_vertex(
                        rect.lerp_inside(Vec2::new(x as f32, y as f32)),
                        rgb(RgbColor::from_hsv(hue, x, 1.0 - y)),
                    );
                    if col > 0 && row > 0 {
                        let i = row * (GRID + 1) + col;
                        mesh.add_triangle(i - GRID - 2, i - GRID - 1, i);
                        mesh.add_triangle(i - GRID - 2, i, i - 1);
                    }
                }
            }
            ui.painter().add(mesh);
            if response.clicked() || response.drag_started() {
                response.request_focus();
            }
            if response.has_focus() && enabled {
                ui.memory_mut(|memory| {
                    memory.set_focus_lock_filter(
                        response.id,
                        egui::EventFilter {
                            horizontal_arrows: true,
                            vertical_arrows: true,
                            ..Default::default()
                        },
                    )
                });
                let keys = ui.input(|input| {
                    use egui::Key::*;
                    (
                        i32::from(input.key_pressed(ArrowRight))
                            - i32::from(input.key_pressed(ArrowLeft)),
                        i32::from(input.key_pressed(ArrowUp))
                            - i32::from(input.key_pressed(ArrowDown)),
                    )
                });
                if keys != (0, 0) {
                    model.edit(|draft| draft.nudge(keys.0, keys.1));
                }
            }
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(7),
                if response.has_focus() {
                    Stroke::new(2.0_f32, ACCENT)
                } else {
                    Stroke::new(1.0_f32, Color32::from_rgb(98, 99, 117))
                },
                egui::StrokeKind::Inside,
            );
            if (response.clicked() || response.dragged())
                && let Some(pointer) = response.interact_pointer_pos()
            {
                let x = ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                let y = ((pointer.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
                let hsv = Hsv {
                    hue,
                    saturation: f64::from(x),
                    brightness: f64::from(1.0 - y),
                };
                model.edit(|draft| draft.set_hsv(hsv));
            }
            response.widget_info(|| {
                WidgetInfo::labeled(
                    WidgetType::Other,
                    enabled,
                    format!(
                        "饱和度 {:.0}% 亮度 {:.0}%，用方向键调节",
                        model.draft().hsv.saturation * 100.0,
                        model.draft().hsv.brightness * 100.0
                    ),
                )
            });
            let marker = rect.lerp_inside(Vec2::new(
                model.draft().hsv.saturation as f32,
                1.0 - model.draft().hsv.brightness as f32,
            ));
            ui.painter()
                .circle_stroke(marker, 8.0, Stroke::new(2.0_f32, Color32::WHITE));
            ui.painter().circle_stroke(
                marker,
                10.0,
                Stroke::new(1.0_f32, Color32::from_black_alpha(150)),
            );

            ui.spacing_mut().slider_width = ui.available_width();
            let mut hue = model.draft().hsv.hue;
            let rail = ui.add(
                Slider::new(&mut hue, 0.0..=360.0)
                    // Quantize user edits only. A preset may have a fractional hue.
                    .clamping(egui::SliderClamping::Edits)
                    .show_value(false)
                    .step_by(1.0),
            );
            rail.widget_info(|| WidgetInfo::slider(enabled, hue, "色相"));
            let range = rail.rect.shrink2(Vec2::new(rail.rect.height() * 0.4, 0.0));
            let center = range.center().y;
            let mut spectrum = Mesh::default();
            for i in 0..=36 {
                let x = egui::lerp(range.x_range(), i as f32 / 36.0);
                let tint = rgb(RgbColor::from_hsv(f64::from(i) * 10.0, 1.0, 1.0));
                spectrum.colored_vertex(Pos2::new(x, center - 5.0), tint);
                spectrum.colored_vertex(Pos2::new(x, center + 5.0), tint);
                if i > 0 {
                    let k = 2 * i;
                    spectrum.add_triangle(k - 2, k - 1, k);
                    spectrum.add_triangle(k - 1, k, k + 1);
                }
            }
            ui.painter().add(spectrum);
            let mark = Pos2::new(egui::lerp(range.x_range(), hue as f32 / 360.0), center);
            ui.painter().circle(
                mark,
                8.0,
                rgb(RgbColor::from_hsv(hue, 1.0, 1.0)),
                Stroke::new(1.7_f32, Color32::WHITE),
            );
            if rail.has_focus() {
                ui.painter()
                    .circle_stroke(mark, 10.0, Stroke::new(1.0_f32, ACCENT));
            }
            if rail.changed() {
                let mut hsv = model.draft().hsv;
                hsv.hue = hue;
                model.edit(|draft| draft.set_hsv(hsv));
            }
            ui.horizontal(|ui| {
                let label = ui.label(RichText::new("HEX").color(MUTED).strong().size(12.0));
                let mut text = model.draft().hex_text.clone();
                let response = ui
                    .add(
                        TextEdit::singleline(&mut text)
                            .margin(Margin::symmetric(9, 8))
                            .char_limit(7)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY),
                    )
                    .labelled_by(label.id);
                if response.changed() {
                    model.edit(|draft| draft.edit_hex(text));
                }
                if response.lost_focus() {
                    model.edit(|draft| draft.commit_hex());
                }
            });
            if !model.draft().color_valid {
                ui.colored_label(Color32::from_rgb(255, 121, 121), "HEX 格式应为 #RRGGBB");
            }
            ui.label(RichText::new("预设颜色").color(MUTED).size(12.0));
            ui.horizontal_wrapped(|ui| {
                for (name, color) in PRESETS {
                    let response = ui
                        .add(
                            Button::new("")
                                .fill(rgb(color))
                                .corner_radius(8)
                                .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(90)))
                                .min_size(Vec2::splat(30.0)),
                        )
                        .on_hover_text(format!("{name} · {}", color.to_hex()))
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, name));
                    if response.has_focus() || response.hovered() {
                        ui.painter().rect_stroke(
                            response.rect.expand(2.0),
                            9,
                            Stroke::new(1.5_f32, ACCENT),
                            egui::StrokeKind::Outside,
                        );
                    }
                    if response.clicked() {
                        model.edit(|draft| draft.set_color(color));
                    }
                }
            });
        });
    });
}

fn settings_page(ui: &mut Ui, model: &mut DesktopModel, commands: &mut Vec<UiCommand>) {
    use led_win::StartupState;
    ScrollArea::vertical().auto_shrink([false,false]).show(ui,|ui|{
        ui.label(RichText::new("设置").size(32.0).strong());
        ui.add_space(12.0);
        card(ui,|ui|{
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new("登录时启动").strong().size(17.0));
            if model.simulation {
                ui.label("模拟模式不会读取或修改 Windows 登录任务。");
                return;
            }
            ui.label(RichText::new("登录 Windows 约 10 秒后在托盘启动，恢复两个灯区上次保存的设置，包括关灯状态。").color(MUTED));
            let settings=&mut model.settings;
            if let Some(error)=&settings.error { ui.colored_label(Color32::from_rgb(255,190,110),error); }
            if let Some(op)=settings.pending {
                ui.label(if op==Operation::Read {"正在读取任务状态…"} else {"正在更新登录任务…"});
                return;
            }
            match settings.state {
                None=>{ui.label("登录任务状态未知");}
                Some(StartupState::DifferentLocation)=>{
                    ui.label("现有灯控任务指向其他位置，当前程序不会自动接管。");
                    if settings.confirm_move {
                        ui.colored_label(Color32::from_rgb(255,190,110),"确认将登录任务改为当前程序并启用自启？原路径将被替换。");
                        if let Ok(path)=std::env::current_exe() { ui.label(path.display().to_string()); }
                        ui.horizontal(|ui|{
                            if ui.button("确认迁移并启用").clicked() { commands.push(UiCommand::Startup(Operation::Migrate)); }
                            if ui.button("取消").clicked() { settings.confirm_move=false; }
                        });
                    } else if ui.button("迁移到当前程序…").clicked() { settings.confirm_move=true; }
                }
                Some(state)=>{
                    let mut enabled=state==StartupState::Enabled;
                    if ui.checkbox(&mut enabled,"登录时自动启动灯控").changed() { commands.push(UiCommand::Startup(Operation::Set(enabled))); }
                }
            }
            if !settings.confirm_move && ui.button("刷新任务状态").clicked() { commands.push(UiCommand::Startup(Operation::Read)); }
        });
        ui.add_space(12.0);
        card(ui,|ui|{
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new("后台播放").strong().size(17.0));
            ui.label(RichText::new("关窗后保留草稿和灯效。点击托盘图标或再次启动可返回窗口。").color(MUTED));
            ui.add_space(6.0);
            for zone in LedZone::ALL {
                let status=model.runtime.playing_scene(zone).map_or("无动态灯效",|scene| get_option(scene.effect).name);
                ui.horizontal(|ui|{
                    ui.label(zone.name());
                    ui.with_layout(Layout::right_to_left(Align::Center),|ui|{ui.label(RichText::new(status).color(ACCENT));});
                });
            }
        });
        ui.add_space(10.0);
        if ui.button("退出灯控并停止播放").clicked() { commands.push(UiCommand::Exit); }
    });
}

fn card(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let compact = ui.ctx().screen_rect().height() < 755.0;
    Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(12)
        .inner_margin(Margin::same(if compact { 11 } else { 16 }))
        .show(ui, |ui| {
            add_contents(ui);
        });
}

fn swatch(ui: &mut Ui, color: RgbColor, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), rgb(color));
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, Color32::from_white_alpha(70)),
        egui::StrokeKind::Inside,
    );
}

fn rgb(color: RgbColor) -> Color32 {
    Color32::from_rgb(color.red, color.green, color.blue)
}

fn with_alpha(color: RgbColor, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.red, color.green, color.blue, alpha)
}

#[cfg(test)]
mod tests {
    use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2};
    use led_runtime::RuntimeSnapshot;

    use super::{UiCommand, load_icon, show};
    use crate::model::DesktopModel;

    fn frame_with_key(model: &mut DesktopModel, key: Key, modifiers: Modifiers) -> Vec<UiCommand> {
        let context = egui::Context::default();
        let assets = load_icon(&context);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1090.0, 812.0))),
            modifiers,
            events: vec![Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..RawInput::default()
        };
        let mut commands = Vec::new();
        let _ = context.run(input, |context| {
            commands = show(context, model, &assets);
        });
        commands
    }

    #[test]
    fn rendering_never_rounds_hue_or_modifies_a_draft() {
        let mut model = DesktopModel::new(RuntimeSnapshot::default());
        for color in ["AD91FF", "2BB5FF", "FF9A31", "BACD04", "01A398", "818181"] {
            model.edit(|d| d.edit_hex(color));
            let before = model.draft().clone();
            let commands = frame_with_key(&mut model, Key::F2, Modifiers::NONE);
            assert!(commands.is_empty());
            assert_eq!(model.draft(), &before);
        }
    }

    #[test]
    fn keyboard_shortcuts_request_apply_and_read() {
        let model = RuntimeSnapshot {
            connected: true,
            ..RuntimeSnapshot::default()
        };
        let mut model = DesktopModel::new(model);
        assert!(
            frame_with_key(&mut model, Key::Enter, Modifiers::CTRL).contains(&UiCommand::Apply)
        );
        assert!(frame_with_key(&mut model, Key::F5, Modifiers::NONE).contains(&UiCommand::Read));
    }
}
