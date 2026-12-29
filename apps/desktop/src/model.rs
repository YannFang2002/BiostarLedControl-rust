use crate::settings::Settings;
use led_core::{LightingEffect, LightingScene, RgbColor, get_option, sample};
use led_runtime::{PlaybackRequest, RuntimeSnapshot, SavedLighting};

pub const PREVIEW_INTERVAL_MS: u64 = 33;
pub const PRESETS: [(&str, RgbColor); 6] = [
    ("红色", RgbColor::new(255, 0, 0)),
    ("琥珀色", RgbColor::new(255, 154, 49)),
    ("绿色", RgbColor::new(0, 255, 0)),
    ("蓝色", RgbColor::new(43, 181, 255)),
    ("紫色", RgbColor::new(173, 145, 255)),
    ("白色", RgbColor::new(255, 255, 255)),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsv {
    pub hue: f64,
    pub saturation: f64,
    pub brightness: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub effect: LightingEffect,
    pub color: RgbColor,
    pub speed: i32,
    pub hsv: Hsv,
    pub hex_text: String,
    pub color_valid: bool,
}

impl Draft {
    fn from_scene(scene: LightingScene) -> Self {
        Self {
            effect: scene.effect,
            color: scene.color,
            speed: scene.speed,
            hsv: rgb_to_hsv(scene.color, 0.0),
            hex_text: format!("#{}", scene.color.to_hex()),
            color_valid: true,
        }
    }

    pub fn scene(&self) -> LightingScene {
        LightingScene::new(self.effect, self.color, self.speed)
    }

    pub fn uses_color(&self) -> bool {
        get_option(self.effect).uses_color
    }

    pub fn edit_hex(&mut self, text: impl Into<String>) {
        self.hex_text = text.into();
        let digits = self
            .hex_text
            .trim()
            .strip_prefix('#')
            .unwrap_or(self.hex_text.trim());
        if let Some(color) = RgbColor::parse(digits) {
            self.color = color;
            self.color_valid = true;
            self.hsv = rgb_to_hsv(color, self.hsv.hue);
        } else {
            self.color_valid = false;
        }
    }

    pub fn commit_hex(&mut self) {
        if self.color_valid {
            self.hex_text = format!("#{}", self.color.to_hex());
        }
    }

    pub fn set_color(&mut self, color: RgbColor) {
        self.color = color;
        self.color_valid = true;
        self.hex_text = format!("#{}", color.to_hex());
        self.hsv = rgb_to_hsv(color, self.hsv.hue);
    }

    pub fn set_hsv(&mut self, hsv: Hsv) {
        self.hsv = Hsv {
            hue: hsv.hue.clamp(0.0, 360.0),
            saturation: hsv.saturation.clamp(0.0, 1.0),
            brightness: hsv.brightness.clamp(0.0, 1.0),
        };
        self.color = RgbColor::from_hsv(self.hsv.hue, self.hsv.saturation, self.hsv.brightness);
        self.hex_text = format!("#{}", self.color.to_hex());
        self.color_valid = true;
    }

    pub fn nudge(&mut self, x: i32, y: i32) {
        self.set_hsv(Hsv {
            hue: self.hsv.hue,
            saturation: self.hsv.saturation + f64::from(x) * 0.025,
            brightness: self.hsv.brightness + f64::from(y) * 0.025,
        });
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Page {
    Lighting,
    Settings,
}

#[derive(Clone, Debug)]
pub struct DesktopModel {
    selected: led_core::LedZone,
    drafts: [Draft; 2],
    pub page: Page,
    pub runtime: RuntimeSnapshot,
    pub settings: Settings,
    pub simulation: bool,
    pub board: Option<(String, String)>,
    seeded: bool,
    preview_visible: bool,
    preview_elapsed_ms: u64,
    preview_frame: Option<RgbColor>,
    preview_dirty: bool,
}

impl DesktopModel {
    pub fn loading(zone: led_core::LedZone, simulation: bool) -> Self {
        let mut model = Self::new(RuntimeSnapshot {
            selected_zone: zone,
            busy: true,
            message: "正在加载灯光设置…".into(),
            ..Default::default()
        });
        model.simulation = simulation;
        model
    }

    pub fn new(runtime: RuntimeSnapshot) -> Self {
        let default = Draft::from_scene(LightingScene::new(
            LightingEffect::Solid,
            RgbColor::new(173, 145, 255),
            3,
        ));
        let mut model = Self {
            selected: runtime.selected_zone,
            drafts: [default.clone(), default],
            runtime,
            page: Page::Lighting,
            settings: Settings::default(),
            simulation: false,
            board: None,
            seeded: false,
            preview_visible: false,
            preview_elapsed_ms: 0,
            preview_frame: None,
            preview_dirty: true,
        };
        model.seed_drafts();
        model
    }

    fn seed_drafts(&mut self) {
        if self.seeded || self.runtime.busy {
            return;
        }
        self.seeded = true;
        for zone in led_core::LedZone::ALL {
            if let Some(saved) = self.runtime.saved(zone) {
                self.drafts[slot(zone)] = Draft::from_scene(saved.scene);
            }
        }
    }

    pub fn selected_zone(&self) -> led_core::LedZone {
        self.selected
    }

    pub fn select_zone(&mut self, zone: led_core::LedZone) {
        self.selected = zone;
        self.reset_preview_clock();
    }

    pub fn draft(&self) -> &Draft {
        &self.drafts[slot(self.selected)]
    }

    pub fn draft_mut(&mut self) -> &mut Draft {
        &mut self.drafts[slot(self.selected)]
    }

    pub fn edit(&mut self, change: impl FnOnce(&mut Draft)) {
        change(self.draft_mut());
        self.reset_preview_clock();
    }

    pub fn set_runtime(&mut self, runtime: RuntimeSnapshot) {
        self.runtime = runtime;
        self.seed_drafts();
    }

    // Mark busy synchronously on the UI thread. A fast double click cannot queue a
    // second action between posting the request and the worker publishing its snapshot.
    pub fn begin(&mut self, request: PlaybackRequest) {
        let (zone, message) = match request {
            PlaybackRequest::Initialize { .. } => return,
            PlaybackRequest::Read(zone) => (zone, "正在读取灯区状态…"),
            PlaybackRequest::Apply(zone, setting) => (
                zone,
                if setting.enabled {
                    "正在应用灯效…"
                } else {
                    "正在关灯…"
                },
            ),
        };
        if self.selected != zone {
            self.select_zone(zone);
        }
        self.runtime.busy = true;
        self.runtime.device_state = None;
        self.runtime.selected_zone = zone;
        self.runtime.message = message.into();
    }

    pub fn finish(&mut self, runtime: RuntimeSnapshot, restore: bool) {
        if self.selected != runtime.selected_zone {
            self.select_zone(runtime.selected_zone);
        }
        let initializing = !self.seeded;
        self.set_runtime(runtime);
        if restore
            && self.runtime.connected
            && let Some(saved) = self.runtime.saved(self.selected)
        {
            self.drafts[slot(self.selected)] = Draft::from_scene(saved.scene);
            self.reset_preview_clock();
        } else if initializing {
            self.reset_preview_clock();
        }
    }

    pub fn can_read(&self) -> bool {
        !self.runtime.busy
    }

    pub fn status(&self) -> String {
        if self.runtime.busy {
            return "正在同步灯区…".into();
        }
        if !self.runtime.connected || self.runtime.selected_zone != self.selected {
            return "灯区状态待读取".into();
        }
        if let Some(scene) = self.runtime.playing_scene(self.selected) {
            return format!("正在播放 · {}", get_option(scene.effect).name);
        }
        match self.runtime.device_state {
            Some(state) if !state.enabled => "控制器 · 关灯".into(),
            Some(state) if state.is_solid => format!("控制器 · 常亮 #{}", state.color.to_hex()),
            Some(state) => format!("控制器 · 模式 0x{:02X}", state.mode),
            None => "灯区状态待读取".into(),
        }
    }

    pub fn apply_request(&self) -> Option<SavedLighting> {
        (self.can_apply()).then(|| SavedLighting {
            enabled: true,
            scene: self.draft().scene(),
        })
    }

    pub fn off_request(&self) -> Option<SavedLighting> {
        self.can_write().then(|| SavedLighting {
            enabled: false,
            scene: self
                .runtime
                .saved(self.selected)
                .map_or_else(|| self.draft().scene(), |saved| saved.scene),
        })
    }

    pub fn restore_request(&self) -> Option<SavedLighting> {
        (self.can_write())
            .then(|| self.runtime.saved(self.selected))
            .flatten()
    }

    pub fn can_write(&self) -> bool {
        self.runtime.connected && self.can_read() && self.runtime.selected_zone == self.selected
    }

    pub fn can_apply(&self) -> bool {
        self.can_write() && (self.draft().color_valid || !self.draft().uses_color())
    }

    pub fn can_restore(&self) -> bool {
        self.can_write() && self.runtime.saved(self.selected).is_some()
    }

    pub fn draft_message(&self) -> &'static str {
        if !self.draft().color_valid && self.draft().uses_color() {
            "请输入六位 HEX 颜色，例如 #FF0000。"
        } else if self.is_applied() {
            "当前灯效已应用。"
        } else {
            "点击应用灯效后，灯光才会改变。"
        }
    }

    fn is_applied(&self) -> bool {
        let zone = self.selected;
        if !self.can_write() {
            return false;
        }
        if let Some(scene) = self.runtime.playing_scene(zone) {
            return scene == self.draft().scene();
        }
        self.draft().effect == LightingEffect::Solid
            && self.runtime.device_state.is_some_and(|state| {
                state.enabled && state.is_solid && state.color == self.draft().color
            })
    }

    pub fn set_preview_visible(&mut self, visible: bool) {
        if self.preview_visible == visible {
            return;
        }
        self.preview_visible = visible;
        if visible {
            self.preview_frame = None;
            self.preview_dirty = true;
        }
    }

    pub fn needs_animation(&self) -> bool {
        self.preview_visible
            && self.page == Page::Lighting
            && self.draft().effect != LightingEffect::Solid
    }

    pub fn advance_preview(&mut self, elapsed_ms: u64) {
        if !self.preview_visible {
            return;
        }
        self.preview_elapsed_ms = self.preview_elapsed_ms.saturating_add(elapsed_ms.min(250));
        self.preview_dirty = true;
    }

    pub fn preview_frame(&mut self) -> RgbColor {
        if self.preview_dirty || self.preview_frame.is_none() {
            self.preview_frame = Some(sample(
                self.draft().scene(),
                self.preview_elapsed_ms as f64 / 1000.0,
            ));
            self.preview_dirty = false;
        }
        self.preview_frame.unwrap_or(self.draft().color)
    }

    fn reset_preview_clock(&mut self) {
        self.preview_elapsed_ms = 0;
        self.preview_frame = None;
        self.preview_dirty = true;
    }
}

pub fn rgb_to_hsv(color: RgbColor, previous_hue: f64) -> Hsv {
    let red = f64::from(color.red) / 255.0;
    let green = f64::from(color.green) / 255.0;
    let blue = f64::from(color.blue) / 255.0;
    let maximum = red.max(green).max(blue);
    let minimum = red.min(green).min(blue);
    let delta = maximum - minimum;
    let brightness = maximum;
    let saturation = if maximum == 0.0 { 0.0 } else { delta / maximum };
    let hue = if delta == 0.0 {
        previous_hue.clamp(0.0, 360.0)
    } else if maximum == red {
        60.0 * ((green - blue) / delta).rem_euclid(6.0)
    } else if maximum == green {
        60.0 * ((blue - red) / delta + 2.0)
    } else {
        60.0 * ((red - green) / delta + 4.0)
    };
    Hsv {
        hue,
        saturation,
        brightness,
    }
}

const fn slot(zone: led_core::LedZone) -> usize {
    match zone {
        led_core::LedZone::RgbHeader => 0,
        led_core::LedZone::Io => 1,
    }
}

#[cfg(test)]
mod tests {
    use led_core::{LedZone, LightingEffect, LightingScene, RgbColor};
    use led_runtime::{RuntimeSnapshot, SavedLighting};

    use super::{DesktopModel, Hsv, PRESETS, PREVIEW_INTERVAL_MS, Page, rgb_to_hsv};

    fn connected() -> RuntimeSnapshot {
        RuntimeSnapshot {
            connected: true,
            saved: [
                Some(SavedLighting {
                    enabled: true,
                    scene: LightingScene::new(LightingEffect::Breathe, RgbColor::new(255, 0, 0), 4),
                }),
                None,
            ],
            ..RuntimeSnapshot::default()
        }
    }

    #[test]
    fn opening_seeds_drafts_from_saved_profiles_without_losing_them_on_close() {
        let mut model = DesktopModel::new(connected());
        assert_eq!(model.draft().effect, LightingEffect::Breathe);
        assert_eq!(model.draft().hex_text, "#FF0000");
        assert_eq!(model.draft().speed, 4);
        model.edit(|draft| draft.set_color(RgbColor::new(1, 2, 3)));
        model.set_preview_visible(false);
        let reopened = DesktopModel::new(model.runtime.clone());
        assert_eq!(
            reopened.draft().color,
            RgbColor::new(255, 0, 0),
            "a fresh window shell seeds from saved settings"
        );
        assert_eq!(
            model.draft().color,
            RgbColor::new(1, 2, 3),
            "the long-lived draft retains unpublished edits"
        );
    }

    #[test]
    fn hex_accepts_optional_hash_and_only_valid_six_digit_values_change_color() {
        let mut model = DesktopModel::new(connected());
        model.edit(|draft| draft.edit_hex("#12abEF"));
        assert_eq!(model.draft().color, RgbColor::new(18, 171, 239));
        assert!(model.draft().color_valid);
        model.edit(|draft| draft.edit_hex("#12"));
        assert!(!model.draft().color_valid);
        assert_eq!(model.draft().color, RgbColor::new(18, 171, 239));
        assert!(!model.can_apply());
        model.edit(|draft| draft.edit_hex("00ff00"));
        assert!(model.can_apply());
        model.edit(|draft| draft.commit_hex());
        assert_eq!(model.draft().hex_text, "#00FF00");
    }

    #[test]
    fn hsv_and_rgb_round_trip_and_grayscale_preserves_hue() {
        let cases = [
            RgbColor::new(255, 0, 0),
            RgbColor::new(0, 255, 0),
            RgbColor::new(0, 0, 255),
            RgbColor::new(255, 154, 49),
            RgbColor::new(173, 145, 255),
        ];
        for color in cases {
            let hsv = rgb_to_hsv(color, 0.0);
            assert_eq!(
                RgbColor::from_hsv(hsv.hue, hsv.saturation, hsv.brightness),
                color
            );
        }
        let gray = rgb_to_hsv(RgbColor::new(128, 128, 128), 271.0);
        assert_eq!(gray.hue, 271.0);
        assert_eq!(gray.saturation, 0.0);
    }

    #[test]
    fn presets_are_exact_six_digit_colors() {
        assert_eq!(PRESETS.len(), 6);
        assert_eq!(PRESETS[0].1.to_hex(), "FF0000");
        assert_eq!(PRESETS[1].1.to_hex(), "FF9A31");
        assert_eq!(PRESETS[2].1.to_hex(), "00FF00");
        assert_eq!(PRESETS[3].1.to_hex(), "2BB5FF");
        assert_eq!(PRESETS[4].1.to_hex(), "AD91FF");
        assert_eq!(PRESETS[5].1.to_hex(), "FFFFFF");
    }

    #[test]
    fn drafts_are_per_zone_and_runtime_updates_do_not_overwrite_them() {
        let mut model = DesktopModel::new(connected());
        model.edit(|draft| draft.set_color(RgbColor::new(10, 20, 30)));
        model.select_zone(LedZone::Io);
        assert_eq!(model.draft().color, RgbColor::new(173, 145, 255));
        model.edit(|draft| draft.set_color(RgbColor::new(40, 50, 60)));
        let mut snapshot = connected();
        snapshot.message = "读取完成".into();
        snapshot.busy = true;
        model.set_runtime(snapshot);
        assert!(!model.can_apply());
        model.select_zone(LedZone::RgbHeader);
        assert_eq!(model.draft().color, RgbColor::new(10, 20, 30));
    }

    #[test]
    fn actions_require_a_connected_idle_device_and_valid_color() {
        let mut model = DesktopModel::new(connected());
        assert!(model.apply_request().is_some());
        assert!(model.restore_request().is_some());
        assert!(model.off_request().is_some());
        model.edit(|draft| draft.edit_hex("#GGGGGG"));
        assert!(model.apply_request().is_none());
        assert!(model.off_request().is_some());
        model.edit(|draft| {
            draft.effect = LightingEffect::Rainbow;
        });
        assert!(model.apply_request().is_some());
        let mut disconnected = model.runtime.clone();
        disconnected.connected = false;
        model.set_runtime(disconnected);
        assert!(model.apply_request().is_none());
    }

    #[test]
    fn applying_and_turning_off_use_the_same_serialized_profile_shapes() {
        let mut model = DesktopModel::new(connected());
        model.edit(|draft| {
            draft.effect = LightingEffect::Candle;
            draft.speed = 5;
            draft.set_color(RgbColor::new(1, 2, 3));
        });
        let applied = model.apply_request().expect("connected and valid");
        assert!(applied.enabled);
        assert_eq!(applied.scene.effect, LightingEffect::Candle);
        assert_eq!(applied.scene.speed, 5);
        assert_eq!(applied.scene.color, RgbColor::new(1, 2, 3));
        let mut runtime = model.runtime.clone();
        runtime.playing[0] = Some(applied.scene);
        model.finish(runtime, false);
        assert_eq!(model.draft_message(), "当前灯效已应用。");
        let off = model.off_request().expect("connected");
        assert!(!off.enabled);
        assert_eq!(off.scene.effect, LightingEffect::Breathe);
    }

    #[test]
    fn preview_is_33ms_friendly_visible_only_and_does_not_touch_runtime() {
        let mut model = DesktopModel::new(connected());
        model.page = Page::Settings;
        model.edit(|draft| {
            draft.effect = LightingEffect::Breathe;
            draft.set_color(RgbColor::new(255, 0, 0));
        });
        let runtime_before = model.runtime.clone();
        model.advance_preview(PREVIEW_INTERVAL_MS);
        assert_eq!(model.preview_frame(), RgbColor::new(255, 0, 0));
        model.set_preview_visible(true);
        assert!(!model.needs_animation());
        model.page = Page::Lighting;
        assert!(model.needs_animation());
        model.advance_preview(PREVIEW_INTERVAL_MS);
        let first = model.preview_frame();
        model.advance_preview(PREVIEW_INTERVAL_MS);
        let second = model.preview_frame();
        assert_ne!(first, second, "breathe advances dynamically");
        model.set_preview_visible(false);
        assert!(!model.needs_animation());
        assert_eq!(model.runtime, runtime_before);
    }

    #[test]
    fn solid_preview_stops_animation_and_hsv_slider_updates_hex() {
        let mut model = DesktopModel::new(connected());
        model.set_preview_visible(true);
        model.edit(|draft| {
            draft.effect = LightingEffect::Solid;
            draft.set_hsv(Hsv {
                hue: 240.0,
                saturation: 1.0,
                brightness: 1.0,
            });
        });
        assert!(!model.needs_animation());
        assert_eq!(model.preview_frame(), RgbColor::new(0, 0, 255));
        assert_eq!(model.draft().hex_text, "#0000FF");
    }

    #[test]
    fn delayed_initialize_seeds_both_drafts_once_and_failed_reads_allow_reconnect() {
        let mut model = DesktopModel::loading(LedZone::RgbHeader, true);
        assert!(!model.can_read() && !model.can_write());
        let mut snapshot = connected();
        snapshot.saved[1] = snapshot.saved[0];
        model.finish(snapshot.clone(), false);
        assert_eq!(model.draft().effect, LightingEffect::Breathe);
        model.edit(|draft| draft.set_color(RgbColor::new(1, 2, 3)));
        model.begin(led_runtime::PlaybackRequest::Read(LedZone::Io));
        assert!(!model.can_read() && !model.can_write());
        assert_eq!(model.draft().color.to_hex(), "FF0000");
        snapshot.selected_zone = LedZone::Io;
        snapshot.connected = false;
        model.finish(snapshot, false);
        assert!(model.can_read() && !model.can_write());
        model.begin(led_runtime::PlaybackRequest::Read(LedZone::RgbHeader));
        model.finish(connected(), false);
        assert_eq!(model.draft().color.to_hex(), "010203");
        assert!(model.can_write());
    }

    #[test]
    fn controller_state_is_distinct_from_draft_and_saved_setting() {
        let mut model = DesktopModel::new(connected());
        model.edit(|d| d.effect = LightingEffect::Solid);
        model.runtime.device_state = Some(led_core::LedState::new(
            true,
            0x81,
            model.draft().color,
            true,
        ));
        assert!(model.is_applied());
        assert!(model.status().contains("#FF0000"));
        model.edit(|d| d.set_color(RgbColor::new(1, 2, 3)));
        assert!(!model.is_applied());
        assert!(model.status().contains("#FF0000"));
        model.runtime.device_state.as_mut().unwrap().enabled = false;
        assert!(model.status().contains("关灯"));
        model.select_zone(LedZone::Io);
        assert!(!model.can_write());
        assert!(model.status().contains("待读取"));
    }
}
