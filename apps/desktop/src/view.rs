use egui::{
    Align, Align2, Button, Color32, ColorImage, ComboBox, CornerRadius, FontId, Frame, Layout,
    Margin, Mesh, Pos2, Rect, RichText, ScrollArea, Sense, SidePanel, Slider, Stroke, TextEdit,
    TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo, WidgetType,
};
use led_core::{LedZone, RgbColor, effects, get_option};

use crate::model::{DesktopModel, Hsv, PRESETS, Page};

const WINDOW: Color32 = Color32::from_rgb(17, 15, 25);
const SIDEBAR: Color32 = Color32::from_rgb(21, 18, 31);
const CARD: Color32 = Color32::from_rgb(27, 23, 40);
const LINE: Color32 = Color32::from_rgb(57, 46, 75);
const TEXT: Color32 = Color32::from_rgb(240, 234, 250);
const MUTED: Color32 = Color32::from_rgb(158, 147, 177);
const ACCENT: Color32 = Color32::from_rgb(181, 148, 255);
const PRIMARY: Color32 = Color32::from_rgb(121, 81, 213);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiCommand {
    SelectZone(LedZone),
    Read,
    Apply,
    Off,
    Restore,
    Exit,
    Back,
}

pub struct VisualAssets {
    pub icon: TextureHandle,
}

pub fn install_style(context: &egui::Context, font: Option<Vec<u8>>) {
    let mut fonts = egui::FontDefinitions::default();
    if let Some(bytes) = font {
        let mut data = egui::FontData::from_owned(bytes);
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
    style.visuals.panel_fill = WINDOW;
    style.visuals.window_fill = CARD;
    style.visuals.extreme_bg_color = Color32::from_rgb(20, 17, 30);
    style.visuals.faint_bg_color = Color32::from_rgb(34, 29, 48);
    style.visuals.selection.bg_fill = Color32::from_rgb(87, 61, 151);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(37, 31, 53);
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
            .exact_height(72.0)
            .frame(
                Frame::new()
                    .fill(SIDEBAR)
                    .stroke(Stroke::new(1.0_f32, LINE))
                    .inner_margin(Margin::symmetric(24, 11)),
            )
            .show(context, |ui| action_bar(ui, model, &mut commands));
    }

    egui::CentralPanel::default()
        .frame(Frame::new().fill(WINDOW).inner_margin(Margin::same(26)))
        .show(context, |ui| match model.page {
            Page::Lighting => lighting_page(ui, model),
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
            ui.label(RichText::new("原型 · 模拟设备").color(MUTED).size(11.0));
        });
    });
    ui.add_space(32.0);
    ui.label(RichText::new("灯区").color(MUTED).strong().size(12.0));
    for zone in LedZone::ALL {
        let selected = model.selected_zone() == zone;
        let label = format!("{}\n{}", zone.name(), zone.id().to_uppercase());
        let response = ui.add_sized(
            [ui.available_width(), 55.0],
            Button::new(RichText::new(label).strong().color(if selected {
                Color32::WHITE
            } else {
                TEXT
            }))
            .selected(selected),
        );
        if response.clicked() {
            commands.push(UiCommand::SelectZone(zone));
        }
    }
    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        card(ui, |ui| {
            ui.label(RichText::new("已连接").color(MUTED).size(11.0));
            ui.label(RichText::new("P2 模拟控制器").strong());
            ui.label(
                RichText::new("BIOSTAR B650 · 只用于原型验证")
                    .color(MUTED)
                    .size(12.0),
            );
            ui.add_space(5.0);
            if ui
                .add_enabled(
                    model.can_write(),
                    Button::new("读取灯区状态").min_size(Vec2::new(ui.available_width(), 34.0)),
                )
                .clicked()
            {
                commands.push(UiCommand::Read);
            }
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
                model.page = Page::Settings;
            }
        }
    });
}

fn lighting_page(ui: &mut Ui, model: &mut DesktopModel) {
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("灯光控制").size(32.0).strong());
                    ui.label(RichText::new(model.selected_zone().name()).color(MUTED));
                });
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let connected = model.runtime.connected;
                    let status = if model.runtime.busy {
                        "正在同步"
                    } else if connected {
                        "模拟设备已连接"
                    } else {
                        "设备未连接"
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
                                        ACCENT
                                    } else {
                                        Color32::from_rgb(255, 139, 139)
                                    })
                                    .size(12.0)
                                    .strong(),
                            );
                        });
                });
            });
            ui.add_space(12.0);
            effect_card(ui, model);
            ui.add_space(12.0);

            ui.columns(2, |columns| {
                preview_card(&mut columns[0], model);
                color_card(&mut columns[1], model);
            });
            ui.add_space(15.0);
            if !model.runtime.message.is_empty() {
                ui.label(
                    RichText::new(&model.runtime.message)
                        .color(MUTED)
                        .size(12.0),
                );
            }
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
                    Button::new(RichText::new("应用灯效").strong())
                        .fill(PRIMARY)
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
    if ui.input(|input| input.modifiers.ctrl && input.key_pressed(egui::Key::Enter))
        && model.can_apply()
    {
        commands.push(UiCommand::Apply);
    }
    if ui.input(|input| input.key_pressed(egui::Key::F5)) && model.can_write() {
        commands.push(UiCommand::Read);
    }
}

fn effect_card(ui: &mut Ui, model: &mut DesktopModel) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("灯效").strong());
                let mut selected = model.draft().effect;
                ComboBox::from_id_salt("effect-picker")
                    .selected_text(get_option(selected).name)
                    .width(190.0)
                    .show_ui(ui, |ui| {
                        for option in effects() {
                            ui.selectable_value(&mut selected, option.effect, option.name);
                        }
                    });
                if selected != model.draft().effect {
                    model.edit(|draft| draft.effect = selected);
                }
                ui.label(
                    RichText::new(get_option(model.draft().effect).description)
                        .color(MUTED)
                        .size(12.0),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!("速度  {}/5", model.draft().speed))
                            .color(MUTED)
                            .size(12.0),
                    );
                    let mut speed = model.draft().speed;
                    if ui
                        .add_sized([170.0, 24.0], Slider::new(&mut speed, 1..=5).integer())
                        .changed()
                    {
                        model.edit(|draft| draft.speed = speed);
                    }
                });
            });
        });
    });
}

fn preview_card(ui: &mut Ui, model: &mut DesktopModel) {
    card(ui, |ui| {
        ui.label(RichText::new("灯光预览").strong().size(17.0));
        let color = model.preview_frame();
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 208.0), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(12), Color32::from_rgb(20, 17, 30));
        let tint = with_alpha(color, 80);
        let center = rect.center();
        for (radius, alpha) in [(96.0, 18), (74.0, 28), (52.0, 42)] {
            painter.circle_filled(
                center,
                radius,
                Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), alpha),
            );
        }
        let bar = Rect::from_center_size(center, Vec2::new((rect.width() - 64.0).max(80.0), 38.0));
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

fn color_card(ui: &mut Ui, model: &mut DesktopModel) {
    card(ui, |ui| {
        ui.label(RichText::new("选择颜色").strong().size(17.0));
        let enabled = model.draft().uses_color();
        ui.add_enabled_ui(enabled, |ui| {
            let hue = model.draft().hsv.hue;
            let hue_color = RgbColor::from_hsv(hue, 1.0, 1.0);
            let (rect, response) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), 157.0),
                Sense::click_and_drag(),
            );
            let hue_color32 = rgb(hue_color);
            let mut mesh = Mesh::default();
            let white = Color32::WHITE;
            let black = Color32::BLACK;
            mesh.colored_vertex(rect.left_top(), white);
            mesh.colored_vertex(rect.right_top(), hue_color32);
            mesh.colored_vertex(rect.right_bottom(), black);
            mesh.colored_vertex(rect.left_bottom(), black);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            ui.painter().add(mesh);
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(7),
                Stroke::new(1.0_f32, Color32::from_rgb(98, 99, 117)),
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
            response.widget_info(|| WidgetInfo::slider(true, hue, "饱和度与亮度"));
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

            let mut hue = model.draft().hsv.hue;
            if ui
                .add(
                    Slider::new(&mut hue, 0.0..=360.0)
                        .show_value(false)
                        .text("色相"),
                )
                .changed()
            {
                let mut hsv = model.draft().hsv;
                hsv.hue = hue;
                model.edit(|draft| draft.set_hsv(hsv));
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("HEX").color(MUTED).strong().size(12.0));
                let mut text = model.draft().hex_text.clone();
                let response = ui.add(
                    TextEdit::singleline(&mut text)
                        .char_limit(7)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY),
                );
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
                            Button::new(RichText::new("●").color(rgb(color)))
                                .fill(with_alpha(color, 55))
                                .min_size(Vec2::splat(34.0)),
                        )
                        .on_hover_text(format!("{name} · {}", color.to_hex()))
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
                    if response.clicked() {
                        model.edit(|draft| draft.set_color(color));
                    }
                }
            });
        });
    });
}

fn settings_page(ui: &mut Ui, model: &mut DesktopModel, commands: &mut Vec<UiCommand>) {
    ui.label(RichText::new("设置").size(32.0).strong());
    ui.label(RichText::new("当前包是 P2 桌面原型，只连接内存模拟设备。").color(MUTED));
    ui.add_space(18.0);
    card(ui, |ui| {
        ui.label(RichText::new("原型验证范围").strong().size(17.0));
        ui.label(
            "中文界面与输入、HEX/HSV 与预设色、33 ms 动态预览、系统 DPI、键盘操作和托盘生命周期。",
        );
        ui.add_space(8.0);
        ui.label(RichText::new("此页面不会连接 PawnIO，也不会写入实机寄存器。").color(MUTED));
        ui.add_space(12.0);
        if ui.button("返回灯光控制").clicked() {
            commands.push(UiCommand::Back);
        }
    });
    ui.add_space(14.0);
    card(ui, |ui| {
        ui.label(RichText::new("后台播放").strong().size(17.0));
        ui.label("关闭主窗口后，托盘和模拟播放线程继续运行。再次打开窗口会重新创建绘制资源。");
        ui.label(
            RichText::new(format!(
                "播放状态：H1 {} / IO {}",
                if model.runtime.playing[0].is_some() {
                    "运行"
                } else {
                    "停止"
                },
                if model.runtime.playing[1].is_some() {
                    "运行"
                } else {
                    "停止"
                }
            ))
            .color(MUTED),
        );
    });
    ui.add_space(18.0);
    if ui.button("退出灯控并停止模拟播放").clicked() {
        commands.push(UiCommand::Exit);
    }
}

fn card(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0_f32, LINE))
        .corner_radius(12)
        .inner_margin(Margin::same(16))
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
