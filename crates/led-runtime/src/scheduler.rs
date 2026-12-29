use std::time::Duration;

use led_core::{LedState, LedZone, LightingEffect, LightingScene, RgbColor, sample};

use crate::profile::{SavedLighting, zone_slot};

#[derive(Clone, Copy, Debug)]
struct PlayingEffect {
    scene: LightingScene,
    last_color: RgbColor,
    started: Duration,
}

#[derive(Debug, Default)]
pub(crate) struct FrameScheduler {
    playing: [Option<PlayingEffect>; 2],
}

impl FrameScheduler {
    pub(crate) fn replace_after_apply(
        &mut self,
        zone: LedZone,
        lighting: SavedLighting,
        confirmed_color: RgbColor,
        started: Duration,
    ) {
        let slot = zone_slot(zone);
        if lighting.enabled && lighting.scene.effect != LightingEffect::Solid {
            self.playing[slot] = Some(PlayingEffect {
                scene: lighting.scene,
                last_color: confirmed_color,
                started,
            });
        } else {
            self.playing[slot] = None;
        }
    }

    pub(crate) fn due_frame(&self, now: Duration) -> Vec<(LedZone, RgbColor)> {
        let mut frame = Vec::new();
        for zone in LedZone::ALL {
            let Some(playing) = self.playing[zone_slot(zone)] else {
                continue;
            };
            let elapsed = now.saturating_sub(playing.started);
            let color = sample(playing.scene, elapsed.as_secs_f64());
            if color != playing.last_color {
                frame.push((zone, color));
            }
        }
        frame
    }

    pub(crate) fn confirm(&mut self, states: &[(LedZone, LedState)]) {
        for &(zone, state) in states {
            if let Some(playing) = self.playing[zone_slot(zone)].as_mut() {
                playing.last_color = state.color;
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        self.playing = [None, None];
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.playing.iter().all(Option::is_none)
    }

    pub(crate) fn scene(&self, zone: LedZone) -> Option<LightingScene> {
        self.playing[zone_slot(zone)].map(|playing| playing.scene)
    }

    pub(crate) fn scenes(&self) -> [Option<LightingScene>; 2] {
        [
            self.playing[0].map(|playing| playing.scene),
            self.playing[1].map(|playing| playing.scene),
        ]
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use led_core::{LedState, LedZone, LightingEffect, LightingScene, RgbColor, sample};

    use super::FrameScheduler;
    use crate::profile::SavedLighting;

    fn scene(effect: LightingEffect, color: RgbColor) -> SavedLighting {
        SavedLighting {
            enabled: true,
            scene: LightingScene::new(effect, color, 3),
        }
    }

    #[test]
    fn due_frame_contains_only_zones_whose_color_changed() {
        let mut scheduler = FrameScheduler::default();
        let red = RgbColor::new(255, 0, 0);
        let green = RgbColor::new(0, 255, 0);
        let breathe = scene(LightingEffect::Breathe, red);
        let blink = scene(LightingEffect::Blink, green);
        scheduler.replace_after_apply(
            LedZone::RgbHeader,
            breathe,
            sample(breathe.scene, 0.0),
            Duration::ZERO,
        );
        scheduler.replace_after_apply(LedZone::Io, blink, sample(blink.scene, 0.0), Duration::ZERO);

        assert!(scheduler.due_frame(Duration::ZERO).is_empty());
        let frame = scheduler.due_frame(Duration::from_millis(190));
        assert_eq!(frame.len(), 1);
        assert_eq!(frame[0].0, LedZone::RgbHeader);
        assert_eq!(frame[0].1, sample(breathe.scene, 0.19));
        scheduler.confirm(&[(LedZone::RgbHeader, LedState::new(true, 1, frame[0].1, true))]);
        assert!(scheduler.due_frame(Duration::from_millis(190)).is_empty());

        let later = scheduler.due_frame(Duration::from_millis(1_400));
        assert!(
            later
                .iter()
                .any(|&(zone, color)| { zone == LedZone::Io && color == RgbColor::default() })
        );
    }

    #[test]
    fn static_disabled_and_replaced_scenes_manage_their_own_zone() {
        let mut scheduler = FrameScheduler::default();
        let red = RgbColor::new(255, 0, 0);
        let dynamic = scene(LightingEffect::Breathe, red);

        scheduler.replace_after_apply(LedZone::Io, dynamic, red, Duration::ZERO);
        scheduler.replace_after_apply(
            LedZone::RgbHeader,
            SavedLighting {
                enabled: true,
                scene: dynamic.scene,
            },
            red,
            Duration::ZERO,
        );
        assert_eq!(scheduler.scene(LedZone::Io), Some(dynamic.scene));
        assert_eq!(scheduler.scene(LedZone::RgbHeader), Some(dynamic.scene));

        scheduler.replace_after_apply(
            LedZone::Io,
            SavedLighting {
                enabled: false,
                scene: dynamic.scene,
            },
            RgbColor::default(),
            Duration::ZERO,
        );
        assert_eq!(scheduler.scene(LedZone::Io), None);
        assert_eq!(scheduler.scene(LedZone::RgbHeader), Some(dynamic.scene));

        scheduler.replace_after_apply(
            LedZone::RgbHeader,
            SavedLighting {
                enabled: true,
                scene: LightingScene::new(LightingEffect::Solid, red, 3),
            },
            red,
            Duration::ZERO,
        );
        assert!(scheduler.is_empty());
        assert!(scheduler.due_frame(Duration::from_secs(60)).is_empty());
    }
}
