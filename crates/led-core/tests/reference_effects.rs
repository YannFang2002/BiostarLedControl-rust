use std::path::PathBuf;

use led_core::{LightingEffect, LightingScene, RgbColor, sample};
use serde_json::Value;
use sha2::{Digest, Sha256};

const EXPECTED_DIGEST: &str = "791CF4D022B8473DCD3A925B0F0DA88BCF0C1DE90B011A9AF31B2AD2952C8BC4";

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("testdata")
        .join("effects-v1.json")
}

#[test]
fn effects_v1_matches_all_reference_frames_and_rgb_digest() {
    let text = std::fs::read_to_string(fixture_path()).expect("读取 effects-v1.json 失败");
    let document: Value = serde_json::from_str(&text).expect("解析 effects-v1.json 失败");

    assert_eq!(document["formatVersion"].as_u64(), Some(1));
    let base_hex = document["baseColor"].as_str().expect("缺少 baseColor");
    let base = RgbColor::parse(base_hex).expect("baseColor 必须是六位十六进制");
    let sample_seconds = document["sampleSeconds"]
        .as_f64()
        .expect("缺少 sampleSeconds");
    let frames_per_case = document["framesPerCase"]
        .as_u64()
        .expect("缺少 framesPerCase") as usize;
    let cases = document["cases"].as_array().expect("缺少 cases");
    let expected_digest = document["sha256Rgb"].as_str().expect("缺少 sha256Rgb");

    assert_eq!(cases.len(), LightingEffect::ALL.len() * 5);
    assert_eq!(frames_per_case, 100);
    assert_eq!(sample_seconds, 0.19);

    let mut raw_rgb = Vec::with_capacity(cases.len() * frames_per_case * 3);
    let mut case_index = 0usize;
    for effect in LightingEffect::ALL {
        for speed in 1..=5 {
            let case = &cases[case_index];
            assert_eq!(case["effect"].as_str(), Some(effect.as_str()));
            assert_eq!(case["speed"].as_i64(), Some(i64::from(speed)));
            let frames = case["frames"].as_array().expect("frames 必须是数组");
            assert_eq!(frames.len(), frames_per_case);

            let scene = LightingScene::new(effect, base, speed);
            for (frame_index, expected_value) in frames.iter().enumerate() {
                let expected_hex = expected_value.as_str().expect("帧必须是字符串");
                let expected = RgbColor::parse(expected_hex).expect("帧必须是六位十六进制");
                let elapsed = frame_index as f64 * sample_seconds;
                let actual = sample(scene, elapsed);
                assert_eq!(
                    actual,
                    expected,
                    "灯效 {} 档位 {} 帧 {} 时间 {:.17} 期望 #{} 实际 #{}",
                    effect.as_str(),
                    speed,
                    frame_index,
                    elapsed,
                    expected.to_hex(),
                    actual.to_hex(),
                );
                raw_rgb.extend_from_slice(&actual.channels());
            }
            case_index += 1;
        }
    }
    assert_eq!(case_index, cases.len());
    assert_eq!(raw_rgb.len(), 12_000);

    let digest: String = Sha256::digest(&raw_rgb)
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect();
    assert_eq!(digest, expected_digest);
    assert_eq!(digest, EXPECTED_DIGEST);
}
