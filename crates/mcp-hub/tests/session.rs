use acp_client::{read_message, write_message};
use anyhow::Result;
use mcp_hub::{Hub, servers};
use project::{Project, Settings};
use serde_json::{Value, json};
use std::{
    fs,
    io::BufReader,
    path::Path,
    process::{Command, Stdio},
};

fn create() -> Result<(tempfile::TempDir, Project)> {
    let dir = tempfile::tempdir()?;
    let p = Project::create(dir.path().join("Test.cutroom"), Settings::default())?;
    project::save_json(&p.root.join("brief.json"), &planner::Brief::default())?;
    Ok((dir, p))
}
#[test]
fn nine_actual_stdio_servers_initialize_list_and_enforce_scopes() -> Result<()> {
    let (_dir, p) = create()?;
    let specs = servers(&p.root, Path::new(env!("CARGO_BIN_EXE_cutroom-mcp")));
    assert_eq!(specs.len(), 9);
    assert_eq!(
        specs.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        [
            "cutroom-index",
            "cutroom-project",
            "cutroom-render",
            "video",
            "motion",
            "photo",
            "sound",
            "vector",
            "animation"
        ]
    );
    for spec in specs {
        let mut child = Command::new(&spec.command)
            .args(&spec.args)
            .current_dir(&p.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut input = child.stdin.take().unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        write_message(
            &mut input,
            &json!({"id":1,"jsonrpc":"2.0","method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{}}}),
        )?;
        let init = read_message(&mut out)?;
        assert_eq!(init["result"]["serverInfo"]["name"], spec.name);
        write_message(
            &mut input,
            &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        )?;
        write_message(
            &mut input,
            &json!({"id":2,"jsonrpc":"2.0","method":"tools/list"}),
        )?;
        let reply = read_message(&mut out)?;
        let tools = reply["result"]["tools"].as_array().unwrap();
        assert!(!tools.is_empty());
        if !spec.name.starts_with("cutroom-") {
            assert!(tools.iter().all(|t| {
                t["name"]
                    .as_str()
                    .unwrap()
                    .starts_with(&format!("{}.", spec.name))
            }));
        }
        write_message(
            &mut input,
            &json!({"id":3,"jsonrpc":"2.0","method":"tools/call","params":{"name":"delete","arguments":{"path":"../outside"}}}),
        )?;
        assert_eq!(read_message(&mut out)?["result"]["isError"], true);
        drop(input);
        assert!(child.wait()?.success());
    }
    Ok(())
}
#[test]
fn artwork_tools_open_only_the_current_project_design() -> Result<()> {
    use craft_adapter::App;
    use render_farm::artwork::Design;
    let (_dir, project) = create()?;
    for (app, mut design) in [
        (App::Vector, Design::default()),
        (App::Animation, Design::scene()),
    ] {
        design.frames = 5;
        let mut hub = Hub::new(&project.root, app.id())?;
        let open = format!("{}.open", app.id());
        let inspect = format!("{}.inspect", app.id());
        assert!(hub.call(&open, &json!({})).is_err());
        let saved = design.save(&project, app, &render_farm::Queue::default())?;
        assert!(hub.call(&open, &json!({"path":saved})).is_err());
        hub.call(&open, &json!({}))?;
        let state = hub.call(&inspect, &json!({}))?;
        assert!(!state.is_null());
        let marker = project
            .root
            .join("craft")
            .join(app.id())
            .join("latest.json");
        project::save_json(&marker, &"../other-project")?;
        assert!(hub.call(&open, &json!({})).is_err());
    }
    Ok(())
}
#[test]
fn real_planner_writes_history_and_rejects_invalid_changes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let shoot = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/launch-demo");
    let (p, lib) = render_farm::import(&shoot, dir.path(), "mock", &render_farm::Queue::default())?;
    project::save_json(&p.root.join("brief.json"), &planner::Brief::default())?;
    let mut hub = Hub::new(&p.root, "cutroom-project")?;
    assert_eq!(
        hub.call("prepare_versions", &json!({}))?
            .as_array()
            .unwrap()
            .len(),
        5
    );
    let before = hub.call("get_plan", &json!({"id":"v1"}))?;
    let mut plan = before.clone();
    plan["beats"][0]["clips"][0]["media_id"] = json!("out-of-scope");
    assert!(hub.call("write_plan", &json!({"plan":plan})).is_err());
    assert_eq!(hub.call("get_plan", &json!({"id":"v1"}))?, before);
    let mut revised = before;
    revised["rationale"] = json!("Launch with the closing idea.");
    hub.call("validate_plan", &json!({"plan":revised}))?;
    hub.call("write_plan", &json!({"plan":revised}))?;
    let history = p.history()?;
    assert_eq!(history.len(), 6);
    assert_eq!(history[5]["detail"]["after"], revised);
    assert!(history[5]["detail"]["before"].is_object());
    let mut index = Hub::new(&p.root, "cutroom-index")?;
    assert_eq!(index.call("summary", &json!({}))?["missing"], json!([4]));
    assert!(index.call("write_plan", &json!({"plan":revised})).is_err());
    assert!(
        hub.call(
            "add_comment",
            &json!({"id":"v1","text":"Faster here","at_s":100})
        )
        .is_err()
    );
    hub.call(
        "add_comment",
        &json!({"id":"v1","text":"Faster here","at_s":2.}),
    )?;
    assert_eq!(
        hub.call("get_comments", &json!({}))?[0]["text"],
        "Faster here"
    );
    assert_eq!(
        hub.call("missing_shot_graphic", &json!({"line":4}))?["text"],
        lib.lines[3].text
    );
    Ok(())
}
#[test]
fn path_injection_and_unlisted_fields_leave_other_files_untouched() -> Result<()> {
    let (temp, p) = create()?;
    let outside = temp.path().join("original");
    fs::write(&outside, "outside")?;
    let mut server = Hub::new(&p.root, "cutroom-project")?;
    for id in ["v0", "v11", "../original", "/tmp", "v1/../outside"] {
        assert!(server.call("get_plan", &json!({"id":id})).is_err());
    }
    assert!(
        server
            .call("write_brief", &json!({"brief":"Ok","path":outside}))
            .is_err()
    );
    let req = json!({"id":3,"method":"tools/call","params":{"name":"write_brief","arguments":{"brief":"Launch"}}});
    assert_eq!(server.handle(&req).unwrap()["result"]["isError"], false);
    assert_eq!(Project::open(&p.root)?.settings.brief, "Launch");
    assert!(
        server
            .handle(&json!({"method":"notifications/initialized"}))
            .is_none()
    );
    assert_eq!(
        server
            .handle(&json!({"id":4,"method":"fs/write_text_file"}))
            .unwrap()["error"]["code"],
        -32601
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, p.root.join("plans/v1.json"))?;
        assert!(server.call("get_plan", &json!({"id":"v1"})).is_err());
    }
    assert_eq!(fs::read_to_string(outside)?, "outside");
    assert_eq!(p.history()?.len(), 1);
    assert_eq!(
        server.call("get_history", &json!({}))?[0]["detail"],
        Value::Null
    );
    Ok(())
}

#[test]
fn live_relay_waits_for_a_complete_request_across_writes() -> Result<()> {
    use interprocess::local_socket::{Stream, prelude::*};
    use media_brain::service::socket_name;
    use std::{io::Write, thread, time::Duration};

    let (_dir, p) = create()?;
    let bin = Path::new(env!("CARGO_BIN_EXE_cutroom-mcp"));
    let ep = craft_adapter::Endpoint::new(craft_adapter::App::Video, 49861)?;
    let group = mcp_hub::TaskServers::new(&p.root, bin, &[ep])?;
    let spec = group.specs.iter().find(|s| s.name == "video").unwrap();
    let mut stream = Stream::connect(socket_name(&spec.args[1])?)?;
    // Accept runs on a 10 ms interval. Give it the header first, just as
    // when the sender gets descheduled halfway through serializing a call.
    stream.write_all(br#"{"id":42,"method":"tools/"#)?;
    stream.flush()?;
    thread::sleep(Duration::from_millis(100));
    stream.write_all(b"list\"}\n")?;
    stream.flush()?;
    let reply = read_message(&mut BufReader::new(&stream))?;
    assert_eq!(reply["id"], 42);
    assert_eq!(reply["result"]["tools"].as_array().unwrap().len(), 3);
    Ok(())
}

#[test]
fn live_stdio_server_is_scoped_and_expires_with_the_task() -> Result<()> {
    let (_dir, p) = create()?;
    let bin = Path::new(env!("CARGO_BIN_EXE_cutroom-mcp"));
    let ep = craft_adapter::Endpoint::new(craft_adapter::App::Video, 49861)?;
    let group = mcp_hub::TaskServers::new(&p.root, bin, &[ep])?;
    let spec = group
        .specs
        .iter()
        .find(|s| s.name == "video")
        .unwrap()
        .clone();
    assert_eq!(spec.args[0], "--relay");
    assert_eq!(spec.args.len(), 2);
    assert!(spec.env.is_empty());
    assert!(!serde_json::to_string(&spec)?.contains("49861"));
    let run = || -> Result<_> {
        let mut child = Command::new(&spec.command)
            .args(&spec.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut input = child.stdin.take().unwrap();
        for request in [
            json!({"id":1,"method":"initialize"}),
            json!({"method":"notifications/initialized"}),
            json!({"id":2,"method":"tools/list"}),
            json!({"id":3,"method":"tools/call","params":{"name":"video.open","arguments":{"id":"v1"}}}),
            json!({"id":4,"method":"tools/call","params":{"name":"sound.inspect"}}),
        ] {
            write_message(&mut input, &request)?;
        }
        drop(input);
        Ok(child.wait_with_output()?)
    };
    let running = run()?;
    assert!(running.status.success());
    let mut lines = std::io::Cursor::new(running.stdout);
    assert_eq!(
        read_message(&mut lines)?["result"]["serverInfo"]["name"],
        "video"
    );
    let listed = read_message(&mut lines)?;
    let names: Vec<_> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["video.inspect", "video.timeline", "video.seek"]);
    for id in 3..=4 {
        let denied = read_message(&mut lines)?;
        assert_eq!(denied["id"], id);
        assert_eq!(denied["result"]["isError"], true);
    }
    drop(group);
    assert!(!run()?.status.success());
    Ok(())
}
