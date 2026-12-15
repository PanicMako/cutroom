use anyhow::Result;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use style_lib::{StyleCard, analyze, analyze_many, blend, starters};

fn refs() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/launch-demo/style-ref")
}
fn assert_linear(a: &Value, b: &Value, c: &Value) {
    match c {
        Value::Object(fields) => {
            for (key, v) in fields {
                if !matches!(key.as_str(), "id" | "name" | "source_count") {
                    assert_linear(&a[key], &b[key], v)
                }
            }
        }
        Value::Number(v) => {
            let expected = 0.6 * a.as_f64().unwrap() + 0.4 * b.as_f64().unwrap();
            assert!((v.as_f64().unwrap() - expected).abs() < 1e-9);
        }
        Value::Bool(_) | Value::String(_) => assert_eq!(a, c),
        _ => panic!("Unexpected data in a style card"),
    }
}

#[test]
fn fixture_measurements_and_storage() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let fast = analyze(&refs().join("fast.mp4"), "Short rhythm")?;
    let slow = analyze(&refs().join("slow.mp4"), "Long rhythm")?;
    assert!(slow.pacing.median_shot_s > 2. * fast.pacing.median_shot_s);
    assert_eq!(fast.pacing.median_shot_s, 0.75);
    assert_eq!(slow.pacing.median_shot_s, 3.);
    assert!(fast.audio.music_energy > slow.audio.music_energy * 2.);
    assert!(fast.captions.present && !slow.captions.present);
    assert!(fast.hook.text_on_screen_in_first_3s);
    assert!(fast.color.saturation > 0.);
    assert_eq!(fast.hook.first_cut_s, 0.75);
    assert!(!fast.meets_pacing(1., 1.));
    assert!(fast.meets_pacing(0.9, 1.));
    let card = blend("Studio mix", &[(&fast, 0.6), (&slow, 0.4)])?;
    assert_eq!(card, blend("Studio mix", &[(&slow, 40.), (&fast, 60.)])?);
    assert_linear(&json!(fast), &json!(slow), &json!(card));
    assert_eq!(analyze_many(&[refs()], "Both")?.source_count, 2);
    card.save(tmp.path())?;
    let files = fs::read_dir(tmp.path())?.collect::<std::io::Result<Vec<_>>>()?;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path().extension().unwrap(), "json");
    let raw = fs::read_to_string(files[0].path())?;
    assert!(!raw.contains("mp4") && !raw.contains("style-ref") && !raw.contains("base64"));
    assert_eq!(StyleCard::read(&files[0].path())?, card);
    Ok(())
}

#[test]
fn schema_is_closed_and_cannot_carry_reference_assets() -> Result<()> {
    let schema = StyleCard::schema();
    assert_eq!(
        schema,
        serde_json::from_str::<Value>(include_str!("../../../schemas/style-card.schema.json"))?
    );
    let validator = jsonschema::validator_for(&schema)?;
    let baseline = json!(starters()[0]);
    assert!(validator.is_valid(&baseline));
    fn audit(node: &Value) {
        if node["type"] == "object" {
            assert_eq!(node["additionalProperties"], false);
        }
        assert_ne!(node["type"], "array");
        if node["type"] == "string" {
            assert!(
                node.get("enum").is_some()
                    || node.get("pattern").is_some()
                    || node["format"] == "uuid"
            );
        }
        if let Some(map) = node.as_object() {
            for child in map.values() {
                audit(child);
            }
        }
    }
    audit(&schema);
    for key in [
        "pixels",
        "samples",
        "frames",
        "path",
        "transcript",
        "graphics",
        "reference",
        "blob",
    ] {
        for location in [
            "",
            "/audio",
            "/captions",
            "/color",
            "/pacing",
            "/hook",
            "/camera",
            "/transitions",
            "/length_s",
        ] {
            let mut value = baseline.clone();
            value.pointer_mut(location).unwrap()[key] = json!([0, 255, 64]);
            assert!(!validator.is_valid(&value));
            assert!(serde_json::from_value::<StyleCard>(value).is_err());
        }
    }
    for name in [
        "/tmp/ref.mp4",
        "C:\\raw.mov",
        "data:audio/wav;base64,AA",
        "https://invalid.invalid/",
    ] {
        let mut value = baseline.clone();
        value["name"] = json!(name);
        assert!(!validator.is_valid(&value));
        assert!(serde_json::from_value::<StyleCard>(value).is_err());
    }
    assert!(analyze(Path::new("https://invalid.invalid/clip.mp4"), "Remote").is_err());
    Ok(())
}

#[test]
fn starters_and_weight_validation() -> Result<()> {
    let cards = starters();
    assert_eq!(
        cards.each_ref().map(|c| c.name.as_str()),
        [
            "Fast tech",
            "Calm cinematic",
            "Energetic reel",
            "Clean product demo"
        ]
    );
    for c in &cards {
        c.validate()?;
    }
    let (a, b) = (&cards[0], &cards[1]);
    let weighted = blend("Weighted", &[(a, 3.), (b, 2.)])?;
    assert_linear(&json!(a), &json!(b), &json!(weighted));
    assert_eq!(
        blend("Tie", &[(a, 1.), (b, 1.)])?,
        blend("Tie", &[(b, 1.), (a, 1.)])?
    );
    for weight in [-1., 0., f64::NAN, f64::INFINITY] {
        assert!(blend("Bad", &[(a, weight)]).is_err());
    }
    assert!(blend("None", &[]).is_err());
    Ok(())
}
