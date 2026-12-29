use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use led_core::{LedZone, LightingEffect, LightingScene, RgbColor};
use serde::Serialize;
use serde_json::{Map, Value};

pub const INVALID_ZONE_WARNING: &str = "已跳过格式无效的灯区设置。";
pub const READ_WARNING: &str = "无法读取上次设置。";
pub const SAVE_WARNING: &str = "灯光已应用，无法保存本次设置。";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SavedLighting {
    pub enabled: bool,
    pub scene: LightingScene,
}

#[derive(Clone, Debug)]
pub struct LightingProfiles {
    path: PathBuf,
    saved: [Option<SavedLighting>; 2],
    read_failed: bool,
}

impl LightingProfiles {
    pub fn open_local() -> Result<Self, String> {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| "无法定位当前用户的本地应用数据目录。".to_owned())?;
        Ok(Self::new(
            base.join("BiostarLedControl").join("lighting.json"),
        ))
    }

    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            saved: [None, None],
            read_failed: false,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn get(&self, zone: LedZone) -> Option<SavedLighting> {
        self.saved[zone_slot(zone)]
    }

    pub fn all(&self) -> [Option<SavedLighting>; 2] {
        self.saved
    }

    pub fn reload(&mut self) -> Option<String> {
        self.saved = [None, None];
        self.read_failed = true;
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.read_failed = false;
                return None;
            }
            Err(_) => return Some(READ_WARNING.to_owned()),
        };
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        let Ok(document) = serde_json::from_slice::<Value>(bytes) else {
            return Some(READ_WARNING.to_owned());
        };
        let Some(entries) = document.as_object() else {
            return Some(READ_WARNING.to_owned());
        };

        self.read_failed = false;
        let mut invalid = false;
        for (id, entry) in entries {
            let Some(zone) = LedZone::find(id) else {
                continue;
            };
            if let Some(saved) = parse_saved(entry) {
                self.saved[zone_slot(zone)] = Some(saved);
            } else {
                invalid = true;
            }
        }
        invalid.then(|| INVALID_ZONE_WARNING.to_owned())
    }

    pub fn remember(&mut self, zone: LedZone, setting: SavedLighting) -> Result<(), String> {
        if self.read_failed {
            return Err(
                "灯光已应用。原配置无法读取，已保留原文件。修复后请重新启动灯控。".to_owned(),
            );
        }
        if !(1..=5).contains(&setting.scene.speed) {
            return Err(SAVE_WARNING.to_owned());
        }
        let mut updated = self.saved;
        updated[zone_slot(zone)] = Some(setting);
        let entries = serialize_entries(updated);
        save_document(&self.path, &entries).map_err(|_| SAVE_WARNING.to_owned())?;
        self.saved = updated;
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StoredProfile {
    enabled: bool,
    effect: &'static str,
    color: String,
    speed: i32,
}

fn serialize_entries(saved: [Option<SavedLighting>; 2]) -> Map<String, Value> {
    let mut entries = Map::new();
    for zone in LedZone::ALL {
        if let Some(setting) = saved[zone_slot(zone)] {
            let stored = StoredProfile {
                enabled: setting.enabled,
                effect: setting.scene.effect.as_str(),
                color: setting.scene.color.to_hex(),
                speed: setting.scene.speed,
            };
            entries.insert(
                zone.id().to_owned(),
                serde_json::to_value(stored).expect("profile fields are serializable"),
            );
        }
    }
    entries
}

fn parse_saved(value: &Value) -> Option<SavedLighting> {
    let fields = value.as_object()?;
    let mut enabled = None;
    let mut effect = None;
    let mut color = None;
    let mut speed = None;

    for (name, value) in fields {
        match name.to_ascii_lowercase().as_str() {
            "enabled" => enabled = Some(value.as_bool()?),
            "effect" => effect = Some(LightingEffect::parse(value.as_str()?)?),
            "color" => color = Some(RgbColor::parse(value.as_str()?)?),
            "speed" => {
                // JsonSerializerDefaults.Web also accepts quoted integer values.
                let value = match value {
                    Value::String(text) if text.bytes().all(|byte| byte.is_ascii_digit()) => {
                        text.parse::<i64>().ok()?
                    }
                    _ => value.as_i64()?,
                };
                if !(1..=5).contains(&value) {
                    return None;
                }
                speed = Some(value as i32);
            }
            _ => {}
        }
    }

    Some(SavedLighting {
        enabled: enabled?,
        scene: LightingScene::new(effect?, color?, speed?),
    })
}

fn save_document(path: &Path, entries: &Map<String, Value>) -> io::Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    if let Some(directory) = directory {
        fs::create_dir_all(directory)?;
    }

    let temporary = temporary_path(path);
    // An existing temporary file belongs to someone else. Only clean up our own file.
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = write_document(file, &temporary, path, entries);
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn write_document(
    mut file: fs::File,
    temporary: &Path,
    path: &Path,
    entries: &Map<String, Value>,
) -> io::Result<()> {
    let document = Value::Object(entries.clone());
    let mut bytes = serde_json::to_vec_pretty(&document).map_err(io::Error::other)?;
    bytes.push(b'\n');
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temporary, path)
}

fn temporary_path(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("lighting.json");
    let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(
        ".{file_name}.{}.{sequence}.tmp",
        std::process::id()
    ))
}

pub(crate) const fn zone_slot(zone: LedZone) -> usize {
    match zone {
        LedZone::RgbHeader => 0,
        LedZone::Io => 1,
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use led_core::{LedZone, LightingEffect, LightingScene, RgbColor};
    use serde_json::{Value, json};

    use super::{
        INVALID_ZONE_WARNING, LightingProfiles, READ_WARNING, SAVE_WARNING, SavedLighting,
    };

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDirectory(PathBuf);

    impl TempDirectory {
        fn new() -> Self {
            let sequence = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "biostar-led-profile-test-{}-{sequence}",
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

    fn first_setting() -> SavedLighting {
        SavedLighting {
            enabled: true,
            scene: LightingScene::new(LightingEffect::Breathe, RgbColor::new(255, 0, 0), 3),
        }
    }

    fn second_setting() -> SavedLighting {
        SavedLighting {
            enabled: false,
            scene: LightingScene::new(LightingEffect::Sunset, RgbColor::new(173, 145, 255), 5),
        }
    }

    #[test]
    fn missing_file_is_empty_without_warning() {
        let temp = TempDirectory::new();
        let mut profiles = LightingProfiles::new(temp.path().join("lighting.json"));
        assert_eq!(profiles.reload(), None);
        assert_eq!(profiles.get(LedZone::RgbHeader), None);
        assert_eq!(profiles.get(LedZone::Io), None);
    }

    #[test]
    fn reload_accepts_case_variants_numeric_effects_and_ignores_unknown_zones() {
        let temp = TempDirectory::new();
        let path = temp.path().join("lighting.json");
        fs::write(
            &path,
            r#"{
              "LED-H1": {"ENABLED": true, "Effect": "1", "Color": "ff0000", "Speed": "3"},
              "led-io": {"enabled": false, "effect": "Sunset", "color": "AD91FF", "speed": 5},
              "unknown": {"enabled": "not-a-boolean"}
            }"#,
        )
        .unwrap();
        let mut profiles = LightingProfiles::new(&path);

        assert_eq!(profiles.reload(), None);
        assert_eq!(profiles.get(LedZone::RgbHeader), Some(first_setting()));
        assert_eq!(profiles.get(LedZone::Io), Some(second_setting()));
    }

    #[test]
    fn invalid_zone_is_isolated_from_the_other_zone() {
        let temp = TempDirectory::new();
        let path = temp.path().join("lighting.json");
        let mut profiles = LightingProfiles::new(&path);
        let invalid_entries = [
            Value::Null,
            json!([]),
            json!(42),
            json!({"enabled": [], "effect": "Blink"}),
            json!({"enabled": true, "effect": "Blink", "color": "011CCC", "speed": 99}),
            json!({"enabled": true, "effect": "Blink", "color": "011CCC", "speed": "3.0"}),
            json!({"effect": "Blink", "color": "011CCC", "speed": 3}),
            json!({"enabled": true, "effect": "8", "color": "011CCC", "speed": 3}),
        ];

        for invalid in invalid_entries {
            let document = json!({
                "led-h1": invalid,
                "LED-IO": {"enabled": false, "effect": "Sunset", "color": "AD91FF", "speed": 5}
            });
            fs::write(&path, serde_json::to_vec(&document).unwrap()).unwrap();
            assert_eq!(profiles.reload(), Some(INVALID_ZONE_WARNING.to_owned()));
            assert_eq!(profiles.get(LedZone::RgbHeader), None);
            assert_eq!(profiles.get(LedZone::Io), Some(second_setting()));
        }
    }

    #[test]
    fn corrupt_root_clears_cache_and_preserves_the_file() {
        let temp = TempDirectory::new();
        let path = temp.path().join("lighting.json");
        let mut profiles = LightingProfiles::new(&path);
        profiles
            .remember(LedZone::RgbHeader, first_setting())
            .unwrap();

        fs::write(&path, b"{broken").unwrap();
        let before = fs::read(&path).unwrap();
        assert_eq!(profiles.reload(), Some(READ_WARNING.to_owned()));
        assert_eq!(profiles.get(LedZone::RgbHeader), None);
        assert_eq!(profiles.get(LedZone::Io), None);
        assert!(profiles.remember(LedZone::Io, second_setting()).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::write(&path, b"\xEF\xBB\xBF{}").unwrap();
        assert_eq!(profiles.reload(), None);
        profiles.remember(LedZone::Io, second_setting()).unwrap();
    }

    #[test]
    fn remember_creates_directories_and_round_trips_compatible_json() {
        let temp = TempDirectory::new();
        let path = temp.path().join("nested").join("lighting.json");
        let mut profiles = LightingProfiles::new(&path);
        profiles
            .remember(LedZone::RgbHeader, first_setting())
            .unwrap();
        profiles.remember(LedZone::Io, second_setting()).unwrap();

        let document: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            document["led-h1"],
            json!({"enabled": true, "effect": "Breathe", "color": "FF0000", "speed": 3})
        );
        assert_eq!(
            document["led-io"],
            json!({"enabled": false, "effect": "Sunset", "color": "AD91FF", "speed": 5})
        );

        let mut reloaded = LightingProfiles::new(&path);
        assert_eq!(reloaded.reload(), None);
        assert_eq!(reloaded.get(LedZone::RgbHeader), Some(first_setting()));
        assert_eq!(reloaded.get(LedZone::Io), Some(second_setting()));
    }

    #[cfg(windows)]
    #[test]
    fn save_failure_keeps_cache_and_old_file_and_cleans_temporary_file() {
        use std::io::Read;
        use std::os::windows::fs::OpenOptionsExt;

        let temp = TempDirectory::new();
        let path = temp.path().join("lighting.json");
        let mut profiles = LightingProfiles::new(&path);
        profiles
            .remember(LedZone::RgbHeader, first_setting())
            .unwrap();
        let before = fs::read(&path).unwrap();
        let mut lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();

        assert_eq!(
            profiles.remember(LedZone::RgbHeader, second_setting()),
            Err(SAVE_WARNING.to_owned())
        );
        assert_eq!(profiles.get(LedZone::RgbHeader), Some(first_setting()));
        let mut locked_bytes = Vec::new();
        lock.read_to_end(&mut locked_bytes).unwrap();
        assert_eq!(locked_bytes, before);
        let temporary_files = fs::read_dir(temp.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "tmp"))
            .count();
        assert_eq!(temporary_files, 0);

        drop(lock);
        let mut reloaded = LightingProfiles::new(&path);
        assert_eq!(reloaded.reload(), None);
        assert_eq!(reloaded.get(LedZone::RgbHeader), Some(first_setting()));
    }
}
