use anyhow::Result;
use media_brain::{Bin, Index, Library, Options};
use planner::*;
use project::{Project, Settings};
use serde_json::{Value, json};
use std::{path::Path, sync::OnceLock};
fn fixtures() -> &'static Library {
    static DATA: OnceLock<Library> = OnceLock::new();
    DATA.get_or_init(|| {
        let tmp = tempfile::tempdir().unwrap();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/launch-demo");
        Index::open(tmp.path())
            .unwrap()
            .scan(&path, &Options::default(), |_| {})
            .unwrap()
    })
}
#[test]
fn five_real_edits_are_structurally_different_and_cover_the_script() -> Result<()> {
    let library = fixtures();
    let plans = plan_versions(library, &Brief::default())?;
    assert_eq!(plans, plan_versions(library, &Brief::default())?);
    assert_eq!(plans.len(), 5);
    let schema: Value =
        serde_json::from_str(include_str!("../../../schemas/edit-plan.schema.json"))?;
    assert_eq!(schema, EditPlan::schema());
    let spec: Value =
        serde_json::from_str(include_str!("../../../templates/editplan.schema.json"))?;
    let validators = [
        jsonschema::validator_for(&schema)?,
        jsonschema::validator_for(&spec)?,
    ];
    let mut lowest = 1f64;
    for (i, plan) in plans.iter().enumerate() {
        assert_eq!(plan.strategy, ALL[i]);
        assert_eq!(plan.duration(), [15., 18., 21., 15., 15.][i]);
        assert_eq!(plan.duration(), plan.strategy.target_seconds());
        let value = serde_json::to_value(plan)?;
        for v in &validators {
            v.validate(&value).unwrap();
        }
        plan.validate(library)?;
        assert_eq!(plan.music.as_ref().unwrap().in_s, 0.25);
        assert!(plan.music.as_ref().unwrap().beat_sync);
        assert!(
            plan.flagged_lines
                .iter()
                .any(|g| g.line == 4 && g.reason == GapReason::MissingFootage)
        );
        assert!(
            plan.beats.iter().flat_map(|b| &b.clips).all(|c| !library
                .by_id(&c.media_id)
                .unwrap()
                .flags
                .contains("shaky"))
        );
        assert!(
            plan.beats
                .iter()
                .flat_map(|b| &b.motion_graphics)
                .any(|g| g.kind == GraphicKind::Title)
        );
        for line in 1..=6 {
            assert!(
                plan.beats.iter().any(|b| b.script_line == Some(line))
                    || plan.flagged_lines.iter().any(|g| g.line == line)
            );
        }
        for b in &plan.beats {
            if let Some(c) = b.clips.iter().find(|c| c.track == Track::Voice) {
                let take = &library.lines[b.script_line.unwrap() - 1].matches[0];
                assert_eq!(c.media_id, take.media_id);
                assert!((b.cues.first().unwrap().at_s + c.in_s - take.start).abs() < 0.001);
                assert!((b.cues.last().unwrap().end_s + c.in_s - take.end).abs() < 0.001);
            }
        }
        assert_eq!(diversity(plan, plan), 0.);
        let mut cosmetic = plan.clone();
        cosmetic.rationale = "New label".into();
        cosmetic.target.aspect = Aspect::Square;
        assert_eq!(diversity(plan, &cosmetic), 0.);
        for other in &plans[..i] {
            let d = diversity(plan, other);
            println!("{} / {} = {d:.3}", plan.id, other.id);
            assert_eq!(d, diversity(other, plan));
            assert!(d > MIN_DIVERSITY);
            lowest = lowest.min(d);
        }
    }
    println!("minimum {lowest:.3}");
    Ok(())
}
#[test]
fn actual_fast_and_slow_styles_adjust_the_cut_grid() -> Result<()> {
    for name in ["fast", "slow"] {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../fixtures/launch-demo/style-ref/{name}.mp4"));
        let style = style_lib::analyze(&file, name)?;
        let plan = plan_versions(
            fixtures(),
            &Brief {
                style: Some(style.clone()),
                ..Default::default()
            },
        )?
        .pop()
        .unwrap();
        let median = style_lib::median(
            &plan
                .beats
                .iter()
                .flat_map(|b| b.clips.iter().filter(|c| c.picture()).map(Clip::duration))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(style.meets_pacing(median, 1.));
        assert_eq!(plan.target.style_card, Some(style.id.to_string()));
    }
    Ok(())
}
#[test]
fn supports_unscripted_speech_silent_montages_and_short_briefs() -> Result<()> {
    let mut library = fixtures().clone();
    library.lines.clear();
    assert_eq!(script_from_footage(&library).len(), 5);
    let brief = Brief {
        versions: 10,
        ..Default::default()
    };
    let ten = plan_versions(&library, &brief)?;
    assert_eq!(ten.len(), 10);
    for p in &ten {
        assert!(p.cues().len() >= 3);
        p.validate(&library)?;
    }
    for i in 0..5 {
        assert!(diversity(&ten[i], &ten[i + 5]) > 0.3);
    }
    library.media.retain(|m| m.bin == Bin::BRoll);
    let mut brief = Brief {
        duration_s: Some(7.25),
        ..Default::default()
    };
    for plan in plan_versions(&library, &brief)? {
        assert_eq!(plan.duration(), 7.25);
        assert!(plan.cues().is_empty() && plan.music.is_none());
    }
    brief.duration_s = Some(0.25);
    for p in plan_versions(fixtures(), &brief)? {
        assert_eq!(p.duration(), 0.25);
        assert!(p.flagged_lines.len() >= 5);
    }
    for n in [0, 11] {
        brief.versions = n;
        assert!(plan_versions(&library, &brief).is_err());
    }
    assert!(plan_versions(&Library::default(), &Brief::default()).is_err());
    Ok(())
}

#[test]
fn agent_tools_validate_before_writing_and_protect_sources() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let project = Project::create(tmp.path(), Settings::default())?;
    let library = fixtures();
    let brief = Brief::default();
    let prompt = agent::prompt(&brief, "Launch it", library)?;
    assert!(
        prompt.contains("Make 5 distinct")
            && prompt.contains("Launch it")
            && !prompt.contains("{{")
    );
    assert!(!prompt.contains("launch-demo/"));
    let proposed = agent::call(&project, library, &brief, "plan_versions", &json!({}))?;
    let args = json!({"plan":proposed[0]});
    for tool in agent::tools().iter().skip(1) {
        jsonschema::validator_for(&tool["inputSchema"])?
            .validate(&args)
            .unwrap();
    }
    agent::call(&project, library, &brief, "validate_plan", &args)?;
    assert!(!project.root.join("plans/v1.json").exists());
    agent::call(&project, library, &brief, "write_plan", &args)?;
    let original = agent::read_plan(&project.root, "v1")?;
    assert_eq!(serde_json::to_value(&original)?, proposed[0]);
    for (path, value) in [
        ("/plan/id", json!("../outside")),
        ("/plan/target/style_strength", json!(1.1)),
        ("/plan/beats/0/clips/0/media_id", json!("other-project")),
        ("/plan/beats/0/clips/0/in_s", json!(-1.)),
        ("/plan/beats/0/clips/0/out_s", json!(5000.)),
        ("/plan/beats/0/cues/0/at_s", json!(9.)),
        ("/plan/beats/0/duration_s", json!(0.01)),
        ("/plan/flagged_lines", json!([])),
        ("/plan/thumbnail_frames_s", json!([0, 1, 2, 3])),
    ] {
        let mut invalid = args.clone();
        *invalid.pointer_mut(path).unwrap() = value;
        assert!(
            agent::call(&project, library, &brief, "write_plan", &invalid).is_err(),
            "{path}"
        );
        assert_eq!(agent::read_plan(&project.root, "v1")?, original);
    }
    let mut invalid = args.clone();
    invalid["plan"]["external_source"] = json!("url");
    assert!(agent::call(&project, library, &brief, "write_plan", &invalid).is_err());
    for bin in [
        Bin::Music,
        Bin::TalkingHead,
        Bin::Graphic,
        Bin::ScreenRecording,
    ] {
        let mut unsafe_library = library.clone();
        for m in &mut unsafe_library.media {
            if m.bin == bin {
                m.path = Path::new("style-ref").join(m.name());
            }
        }
        assert!(original.validate(&unsafe_library).is_err(), "{bin:?}");
    }
    Ok(())
}
