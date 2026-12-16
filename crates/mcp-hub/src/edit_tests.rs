use crate::{
    Action, Hub,
    access::{Access, Purpose},
};
use anyhow::{Context, Result};
use planner::Brief;
use render_farm::Queue;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

fn issue(hub: &mut Hub, name: &str, args: Value) -> Value {
    let r=hub.handle(&json!({"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":name,"arguments":args}})).unwrap();
    assert_eq!(r["result"]["isError"], true, "{name}");
    serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}
fn fixture() -> Result<(
    tempfile::TempDir,
    project::Project,
    media_brain::Library,
    Brief,
)> {
    let dir = tempfile::tempdir()?;
    let shoot = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/launch-demo");
    let (project, library) = render_farm::import(&shoot, dir.path(), "test", &Queue::default())?;
    let brief = Brief {
        versions: 1,
        ..Default::default()
    };
    brief.save(&project)?;
    Ok((dir, project, library, brief))
}

#[test]
fn validation_reports_beat_field_rule_and_rejects_stale_or_replayed_references() -> Result<()> {
    let (_dir, p, lib, brief) = fixture()?;
    let mut h = Hub::new(&p.root, "cutroom-project")?;
    let a = Access {
        purpose: Purpose::Task(Action::Storyboard),
        ..Default::default()
    };
    let mut index = Hub::new(&p.root, "cutroom-index")?;
    h.scope(a.clone());
    index.scope(a);
    let plan = planner::plan_versions(&lib, &brief)?.remove(0);
    let mut bad = json!(plan);
    bad["beats"][1]["clips"][0]["media_id"] = json!("outside");
    let err = issue(&mut h, "validate_plan", json!({"plan":bad}));
    assert_eq!(err["field"], "plan.beats[1].clips[0].media_id");
    assert_eq!(err["beat"], 2);
    assert_eq!(err["rule"], "indexed_source");
    assert!(!err["correction"].as_str().unwrap().is_empty());
    bad = json!(plan);
    bad["beats"][1]["clips"][0]
        .as_object_mut()
        .unwrap()
        .remove("out_s");
    let err = issue(&mut h, "validate_plan", json!({"plan":bad}));
    assert_eq!(err["field"], "plan.beats[1].clips[0].out_s");
    assert_eq!(err["rule"], "required");
    let data = json!({"plan":plan});
    assert_eq!(
        issue(&mut h, "write_plan", data.clone())["rule"],
        "validate_first"
    );
    h.call("validate_plan", &data)?;
    assert_eq!(
        issue(&mut h, "write_plan", data.clone())["rule"],
        "read_first"
    );
    index.call("summary", &json!({}))?;
    h.call("get_brief", &json!({}))?;
    let key = h.call("validate_plan", &data)?["validation_id"].clone();
    let request = json!({"validation_id":key});
    let mut unrelated = Hub::new(&p.root, "cutroom-project")?;
    assert_eq!(
        issue(&mut unrelated, "write_plan", request.clone())["rule"],
        "validate_first"
    );
    h.call("write_plan", &request)?;
    assert_eq!(
        issue(&mut h, "write_plan", request)["rule"],
        "validate_first"
    );
    let key = h.call("validate_plan", &data)?["validation_id"].clone();
    let mut manual = plan.clone();
    manual.rationale = "A manual intervention".into();
    planner::review::save_plan(&p, &lib, &manual, "user", "Small change")?;
    assert!(h.call("write_plan", &json!({"validation_id":key})).is_err());
    assert_eq!(planner::agent::read_plan(&p.root, "v1")?, manual);
    assert_eq!(p.history()?[0]["detail"]["planning"]["source"], "direct");
    assert_eq!(
        issue(&mut h, "write_brief", json!({"brief":"overwrite"}))["rule"],
        "scope"
    );
    Ok(())
}

#[test]
fn approved_edits_reopen_in_four_native_formats_and_denials_leave_documents_untouched() -> Result<()>
{
    let (_dir, p, lib, brief) = fixture()?;
    let q = Queue::default();
    let plans = planner::plan_versions(&lib, &brief)?;
    planner::review::save_plan(&p, &lib, &plans[0], "user", "Initial edit")?;
    let previews = render_farm::previews(&p, &lib, &plans, &q)?;
    render_farm::export(&p, &lib, &plans, previews, &q)?;
    let questions = Arc::new(Mutex::new(vec![]));
    let approval = questions.clone();
    let access = Access {
        purpose: Purpose::Chat,
        approve: Some(Arc::new(move |s| {
            approval.lock().unwrap().push(s);
            true
        })),
        ..Default::default()
    };
    let mut h = Hub::new(&p.root, "video")?;
    let path = p.root.join("craft/film/v1.fcproj");
    let digest = media_brain::hash(&path)?;
    assert_eq!(
        issue(&mut h, "video.color", json!({"clip":1,"look":"warm"}))["rule"],
        "scope"
    );
    h.scope(Access {
        purpose: Purpose::Chat,
        approve: Some(Arc::new(|_| false)),
        ..Default::default()
    });
    let v = json!({"id":"v1"});
    assert_eq!(
        issue(&mut h, "video.color", json!({"clip":1,"look":"warm"}))["rule"],
        "open_first"
    );
    h.call("video.open", &v)?;
    let timeline = h.call("video.timeline", &json!({}))?;
    let item = &timeline["video"][0]["items"][0];
    let clip = item["clip"].as_u64().unwrap();
    let audio = timeline["audio"][0]["items"][0]["clip"].as_u64().unwrap();
    assert_eq!(
        issue(
            &mut h,
            "video.trim",
            json!({"clip":clip,"edge":"out","frames":-1})
        )["rule"],
        "permission_denied"
    );
    assert_eq!(media_brain::hash(&path)?, digest);
    for (app, name, arguments) in [
        (
            "video",
            "video.trim",
            json!({"clip":clip,"edge":"out","frames":-3}),
        ),
        (
            "video",
            "video.move",
            json!({"clip":clip,"track":"V1","at_s":0.125}),
        ),
        ("video", "video.transition", json!({"clip":clip,"frames":3})),
        ("video", "video.color", json!({"clip":clip,"look":"warm"})),
        ("video", "video.level", json!({"clip":audio,"db":-3.})),
        (
            "motion",
            "motion.title",
            json!({"text":"Launch title","color":"#eeeeff","x":100,"y":80,"size":32}),
        ),
        (
            "photo",
            "photo.cover",
            json!({"text":"New cover","color":"#eeeeff","x":20,"y":42,"size":40}),
        ),
        ("sound", "sound.level", json!({"track":1,"db":-3.})),
    ] {
        let mut h = Hub::new(&p.root, app)?;
        h.scope(access.clone());
        let open = format!("{app}.open");
        let inspect = format!("{app}.inspect");
        h.call(&open, &v)?;
        let doc = h.call(&inspect, &json!({}))?;
        assert!(doc.get("path").is_none());
        let mut args = arguments;
        if app == "sound" {
            args["track"] = doc["tracks"][0]["id"].clone();
        }
        let mut escape = args.clone();
        escape["path"] = json!("../../original");
        assert_eq!(issue(&mut h, name, escape)["rule"], "properties");
        let reply = h
            .call(name, &args)
            .with_context(|| format!("editing {name}"))?;
        assert_eq!(reply["saved"], true);
        h.call(&open, &v)
            .with_context(|| format!("reopen {name}"))?;
        let reopened = h.call(&inspect, &json!({}))?;
        assert!(!reopened.is_null());
        let history = p.history()?;
        let last = history.last().unwrap();
        assert_eq!(last["action"], name);
        assert_eq!(last["detail"]["approved"], true);
        let absolute = |key: &str| {
            p.scoped(Path::new(last["detail"][key].as_str().unwrap()))
                .unwrap()
        };
        assert_ne!(
            media_brain::hash(&absolute("previous"))?,
            media_brain::hash(&absolute("document"))?,
            "{name}"
        );
        if name == "video.trim" {
            let new = h.call("video.timeline", &json!({}))?;
            assert_eq!(
                new["video"][0]["items"][0]["durationFrames"].as_i64(),
                item["durationFrames"].as_i64().map(|n| n - 3)
            );
        }
    }
    assert_eq!(questions.lock().unwrap().len(), 8);
    Ok(())
}

#[test]
fn questions_and_refusals_leave_project_and_unsaved_brief_untouched() -> Result<()> {
    let (_dir, p, lib, mut brief) = fixture()?;
    let snapshots = || {
        [
            "brief.json",
            "project.toml",
            "assets.json",
            "plans/inputs.json",
            "plans/v1.json",
            "plans/v2.json",
            "history.jsonl",
        ]
        .map(|path| std::fs::read(p.root.join(path)).ok())
    };
    let original = snapshots();
    brief.versions = 2;
    let plans = planner::plan_versions(&lib, &brief)?;
    let prompts = Arc::new(Mutex::new(vec![]));
    let answers = prompts.clone();
    let access = Access {
        purpose: Purpose::Chat,
        draft_brief: Some(Arc::new((brief, "A pending brief".into()))),
        approve: Some(Arc::new(move |prompt| {
            answers.lock().unwrap().push(prompt);
            false
        })),
        ..Default::default()
    };
    let mut hub = Hub::new(&p.root, "cutroom-project")?;
    hub.scope(access.clone());
    let brief = hub.call("get_brief", &json!({}))?;
    assert_eq!(brief["options"]["versions"], 2);
    assert_eq!(brief["brief"], "A pending brief");
    assert_eq!(hub.call("list_plans", &json!({}))?, json!([]));
    assert_eq!(
        issue(&mut hub, "get_plan", json!({"id":"v1"}))["rule"],
        "new_batch"
    );
    for i in [1, 0, 0] {
        let validated = hub.call("validate_plan", &json!({"plan":plans[i]}))?;
        let denied = issue(
            &mut hub,
            "write_plan",
            json!({"validation_id":validated["validation_id"]}),
        );
        assert_eq!(
            denied["rule"],
            if i == 1 {
                "version_order"
            } else {
                "permission_denied"
            }
        );
        assert_eq!(snapshots(), original);
    }
    let questions = prompts.lock().unwrap();
    assert_eq!(questions.len(), 1);
    assert!(questions[0].contains("1 approved cut") && questions[0].contains("2 requested"));
    drop(questions);
    let mut rendering = Hub::new(&p.root, "cutroom-render")?;
    rendering.scope(access);
    assert_eq!(issue(&mut rendering, "export", json!({}))["rule"], "scope");
    Ok(())
}

#[test]
fn stop_between_approval_and_commit_revokes_authority_even_if_the_answer_is_yes() -> Result<()> {
    let (_dir, p, lib, brief) = fixture()?;
    let plan = planner::plan_versions(&lib, &brief)?.remove(0);
    let mut hub = Hub::new(&p.root, "cutroom-project")?;
    let stop = acp_client::Stop::default();
    let pending = stop.clone();
    hub.scope(Access {
        purpose: Purpose::Chat,
        stop,
        approve: Some(Arc::new(move |_| {
            pending.cancel();
            true
        })),
        ..Default::default()
    });
    let validated = hub.call("validate_plan", &json!({"plan":plan}))?;
    let denied = issue(
        &mut hub,
        "write_plan",
        json!({"validation_id":validated["validation_id"]}),
    );
    assert_eq!(denied["rule"], "cancelled");
    assert!(p.history()?.is_empty());
    assert!(!p.root.join("plans/v1.json").exists());
    Ok(())
}

#[test]
fn chat_validates_precise_revisions_against_the_version_that_was_actually_read() -> Result<()> {
    let (_dir, p, lib, brief) = fixture()?;
    let plan = planner::plan_versions(&lib, &brief)?.remove(0);
    planner::review::save_plan(&p, &lib, &plan, "user", "Initial edit")?;
    let decisions = Arc::new(Mutex::new(vec![]));
    let questions = decisions.clone();
    let mut hub = Hub::new(&p.root, "cutroom-project")?;
    hub.scope(Access {
        purpose: Purpose::Chat,
        approve: Some(Arc::new(move |prompt| {
            questions.lock().unwrap().push(prompt);
            true
        })),
        ..Default::default()
    });
    let tools = hub.handle(&json!({"id":0,"method":"tools/list"})).unwrap();
    let schema = &tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "validate_plan")
        .unwrap()["inputSchema"];
    let validation = jsonschema::validator_for(schema)?;
    let text = "Daylight focus";
    let ask = json!({"revision":{"id":"v1","changes":[{"op":"add_graphic","kind":"lower_third","text":text,"at_s":4.0,"duration_s":0.5}]}});
    assert!(validation.is_valid(&ask));
    assert!(validation.is_valid(&json!({"plan":plan})));
    let mut ambiguous = ask.clone();
    ambiguous["plan"] = json!(plan);
    assert!(!validation.is_valid(&ambiguous));
    assert_eq!(
        issue(&mut hub, "validate_plan", ambiguous)["rule"],
        "one_of"
    );
    assert_eq!(
        issue(&mut hub, "validate_plan", ask.clone())["rule"],
        "read_first"
    );
    let get = json!({"id":"v1"});
    assert_eq!(hub.call("get_plan", &get)?, json!(plan));
    let mut invalid = ask.clone();
    invalid["revision"]["changes"][0]["duration_s"] = json!(10.);
    let err = issue(&mut hub, "validate_plan", invalid);
    assert_eq!(err["beat"], 2);
    assert_eq!(err["rule"], "graphic_duration");
    assert!(err["field"].as_str().unwrap().ends_with(".duration_s"));
    let mut manual = plan.clone();
    manual.rationale = "A change after the read".into();
    planner::review::save_plan(&p, &lib, &manual, "user", "Manual change")?;
    assert_eq!(
        issue(&mut hub, "validate_plan", ask.clone())["rule"],
        "stale_base"
    );
    hub.call("get_plan", &get)?;
    let validated = hub.call("validate_plan", &ask)?;
    assert_eq!(planner::agent::read_plan(&p.root, "v1")?, manual);
    assert!(decisions.lock().unwrap().is_empty());
    hub.call(
        "write_plan",
        &json!({"validation_id":validated["validation_id"]}),
    )?;
    let mut expected = manual.clone();
    expected.beats[1].motion_graphics.push(planner::Graphic {
        kind: planner::GraphicKind::LowerThird,
        text: text.into(),
        at_s: 1.5,
        duration_s: 0.5,
    });
    assert_eq!(planner::agent::read_plan(&p.root, "v1")?, expected);
    let questions = decisions.lock().unwrap();
    assert_eq!(questions.len(), 1);
    assert!(questions[0].contains(text) && questions[0].contains("4.00–4.50 s"));
    drop(questions);
    assert_eq!(
        p.history()?.last().unwrap()["detail"]["planning"]["notation"],
        "revision"
    );

    hub.call("get_plan", &get)?;
    let sequence = json!({"revision":{"id":"v1","changes":[
        {"op":"caption","beat":1,"cue":1,"text":"In the studio."},
        {"op":"music_level","gain_db":-17.5},
        {"op":"clip_level","beat":1,"clip":1,"gain_db":-1.5},
        {"op":"transition","beat":1,"clip":2,"transition":"dissolve"},
        {"op":"replace_picture","beat":1,"clip":2,"media_id":plan.beats[1].clips[1].media_id,"in_s":0.},
        {"op":"move_beat","from":1,"to":2}
    ]}});
    assert!(validation.is_valid(&sequence));
    for (args, rule) in [
        (
            json!({"op":"caption","beat":0,"cue":1,"text":"Reject."}),
            "item_number",
        ),
        (json!({"op":"move_beat","from":1,"to":90}), "item_number"),
        (
            json!({"op":"replace_picture","beat":1,"clip":1,"media_id":"outside","in_s":0}),
            "picture",
        ),
        (json!({"op":"music_level","gain_db":1024}), "range"),
        (
            json!({"op":"clip_level","beat":1,"clip":1,"gain_db":-1000}),
            "range",
        ),
    ] {
        assert_eq!(
            issue(
                &mut hub,
                "validate_plan",
                json!({"revision":{"id":"v1","changes":[args]}})
            )["rule"],
            rule
        );
    }
    let v = hub.call("validate_plan", &sequence)?;
    hub.call("write_plan", &json!({"validation_id":v["validation_id"]}))?;
    let final_plan = planner::agent::read_plan(&p.root, "v1")?;
    assert_eq!(final_plan.beats[0], expected.beats[1]);
    assert_eq!(final_plan.beats[2..], expected.beats[2..]);
    assert_eq!(final_plan.beats[1].cues[0].text, "In the studio.");
    assert_eq!(final_plan.music.unwrap().gain_db, -17.5);
    assert_eq!(final_plan.beats[1].clips[0].gain_db, -1.5);
    assert_eq!(
        final_plan.beats[1].clips[1].transition_in,
        planner::Transition::Dissolve
    );
    assert_eq!(
        final_plan.beats[1].clips[1].media_id,
        plan.beats[1].clips[1].media_id
    );
    assert_eq!(decisions.lock().unwrap().len(), 2);
    Ok(())
}

#[test]
fn session_scopes_expose_only_requested_mutations_and_valid_schemas() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let p = project::Project::create(dir.path(), Default::default())?;
    let tools = |server: &str, purpose: Purpose| -> Result<Vec<String>> {
        let mut hub = Hub::new(&p.root, server)?;
        hub.scope(Access {
            purpose,
            approve: Some(Arc::new(|_| true)),
            ..Default::default()
        });
        let response = hub.handle(&json!({"id":0,"method":"tools/list"})).unwrap();
        let mut names = vec![];
        for tool in response["result"]["tools"].as_array().unwrap() {
            let name = tool["name"].as_str().unwrap();
            let input = &tool["inputSchema"];
            jsonschema::validator_for(input)?;
            assert_eq!(input["additionalProperties"], false, "{name}");
            if tool["annotations"]["readOnlyHint"] == false {
                names.push(name.to_string());
            }
        }
        names.sort();
        Ok(names)
    };
    for (action, scope, allowed) in [
        (
            Action::Storyboard,
            "cutroom-project",
            vec!["prepare_versions", "write_plan"],
        ),
        (Action::Preview, "cutroom-project", vec![]),
        (Action::Export, "cutroom-project", vec![]),
        (
            Action::Comment(1),
            "cutroom-project",
            vec!["resolve_comment"],
        ),
        (Action::All, "cutroom-render", vec!["export", "preview"]),
        (Action::Preview, "cutroom-render", vec!["preview"]),
        (Action::Export, "cutroom-render", vec!["export"]),
        (Action::Storyboard, "cutroom-render", vec![]),
    ] {
        assert_eq!(tools(scope, Purpose::Task(action))?, allowed);
    }
    for (name, allowed) in [
        ("cutroom-index", vec![]),
        ("cutroom-render", vec![]),
        (
            "cutroom-project",
            vec![
                "add_comment",
                "mix_versions",
                "redo",
                "resolve_comment",
                "undo",
                "write_plan",
            ],
        ),
        (
            "video",
            vec![
                "video.color",
                "video.level",
                "video.move",
                "video.seek",
                "video.transition",
                "video.trim",
            ],
        ),
        ("motion", vec!["motion.title"]),
        ("photo", vec!["photo.cover"]),
        ("sound", vec!["sound.level"]),
        ("vector", vec![]),
        ("animation", vec![]),
    ] {
        assert_eq!(tools(name, Purpose::Chat)?, allowed);
    }
    Ok(())
}

#[test]
fn review_approval_cannot_affect_a_newer_revision_or_a_changed_source() -> Result<()> {
    use planner::{agent::read_plan, review};
    let (_dir, project, lib, mut brief) = fixture()?;
    brief.versions = 2;
    brief.save(&project)?;
    let plans = planner::plan_versions(&lib, &brief)?;
    for plan in &plans {
        review::save_plan(&project, &lib, plan, "user", "First story")?;
    }
    let mut revised = plans[0].clone();
    revised.rationale = "A revised direction".into();
    review::save_plan(&project, &lib, &revised, "user", "Change the direction")?;
    let mut hub = Hub::new(&project.root, "cutroom-project")?;
    let approvals = Arc::new(Mutex::new(Vec::new()));
    let prompts = approvals.clone();
    let other_view = project.clone();
    let manual_media = lib.clone();
    hub.scope(Access {
        purpose: Purpose::Chat,
        approve: Some(Arc::new(move |prompt| {
            let mut prompts = prompts.lock().unwrap();
            prompts.push(prompt);
            // Simulate a user edit while the decision is on screen. The
            // approval callback must run without a lock on the project.
            let version = if prompts.len() == 1 { "v1" } else { "v2" };
            let mut newer = read_plan(&other_view.root, version).unwrap();
            newer.rationale = format!("Newer manual edit {}", prompts.len());
            review::save_plan(&other_view, &manual_media, &newer, "user", "Adjust the cut")
                .unwrap();
            true
        })),
        ..Default::default()
    });
    for (tool, args) in [
        ("undo", json!({"id":"v1"})),
        (
            "mix_versions",
            json!({"id":"v1","hook":"v2","middle":"v1","ending":"v2"}),
        ),
        (
            "add_comment",
            json!({"id":"v2","text":"Trim this clip","at_s":0.5}),
        ),
    ] {
        let err = issue(&mut hub, tool, args);
        assert_eq!(err["rule"], "stale_base", "{tool}: {err}");
    }
    assert!(review::comments(&project)?.is_empty());
    assert_eq!(
        read_plan(&project.root, "v1")?.rationale,
        "Newer manual edit 1"
    );
    assert_eq!(
        read_plan(&project.root, "v2")?.rationale,
        "Newer manual edit 3"
    );
    assert!(project.history()?.iter().all(|row| row["actor"] == "user"));
    assert_eq!(approvals.lock().unwrap().len(), 3);
    hub.scope(Access {
        purpose: Purpose::Chat,
        approve: Some(Arc::new(|_| true)),
        ..Default::default()
    });
    hub.call("undo", &json!({"id":"v1"}))?;
    assert_eq!(read_plan(&project.root, "v1")?, revised);
    hub.call("redo", &json!({"id":"v1"}))?;
    assert_eq!(
        read_plan(&project.root, "v1")?.rationale,
        "Newer manual edit 1"
    );
    Ok(())
}

#[test]
fn connection_diagnostics_can_list_chat_tools_but_cannot_read_or_write() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let p = project::Project::create(dir.path(), Default::default())?;
    let mut hub = Hub::new(&p.root, "cutroom-project")?;
    let (tx, rx) = std::sync::mpsc::channel();
    hub.scope(Access {
        purpose: Purpose::Chat,
        approve: Some(Arc::new(|_| {
            panic!("A diagnostic must never reach approval")
        })),
        listing: Some(tx),
        ..Default::default()
    });
    let response = hub.handle(&json!({"id":1,"method":"tools/list"})).unwrap();
    let (server, tools) = rx.try_recv()?;
    assert_eq!(server, "cutroom-project");
    assert_eq!(
        tools.len(),
        response["result"]["tools"].as_array().unwrap().len()
    );
    for tool in ["get_brief", "write_plan"] {
        assert!(tools.iter().any(|s| s == tool));
        let reply = hub
            .handle(&json!({"id":2,"method":"tools/call","params":{"name":tool,"arguments":{}}}))
            .unwrap();
        assert_eq!(reply["result"]["isError"], true);
        assert_eq!(
            reply["result"]["content"][0]["text"],
            "Connection checks can only list tools."
        );
    }
    assert!(p.history()?.is_empty());
    Ok(())
}
