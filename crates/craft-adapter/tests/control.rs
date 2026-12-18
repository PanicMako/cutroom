//! Test the JSON-lines framing independently of window availability. The native
//! window and actual input effects are exercised by the embed-check harness.
use anyhow::Result;
use craft_adapter::{
    APPS, App, Endpoint,
    Intent::*,
    ModuleHome, Session,
    installation::{Record, Source},
};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    thread,
    time::Duration,
};

fn desktop_fixture(home: &ModuleHome, app: App, source: Source) -> Result<()> {
    fs::create_dir_all(home.folder(app))?;
    fs::create_dir_all(home.metadata(app).parent().unwrap())?;
    let link = home.folder(app).join("current");
    if link.symlink_metadata().is_ok() {
        fs::remove_file(&link)?;
    }
    if let Source::Managed(version) = &source {
        let binary = home.binary(app, &source, false).unwrap();
        fs::create_dir_all(binary.parent().unwrap())?;
        fs::write(binary, b"managed")?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(version, link)?;
        #[cfg(not(unix))]
        fs::write(link, version)?;
    }
    project::save_json(
        &home.metadata(app),
        &Record {
            active: source,
            ..Record::default()
        },
    )
}

#[test]
fn desktop_launch_pins_only_the_leased_editor_on_update_and_rollback() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let home = ModuleHome::with_bundle(root.join("managed"), root);
    let shared = root.join("versions.json");
    fs::write(&shared, b"standalone preferences")?;
    let pins: Value = toml::from_str(include_str!("../../../modules/index.toml"))?;
    for app in APPS {
        let profile = root.join("editor profiles").join(app.slug());
        fs::create_dir_all(&profile)?;
        fs::write(root.join(app.executable(false)), b"bundled")?;
        let endpoint = Endpoint::new(app, 12345)?;
        let tag = pins["modules"][app.id()]["tag"].as_str().unwrap();
        let path = profile.canonicalize()?.join("cutroom-versions.json");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&shared, &path)?;
        for (source, expected) in [
            (Source::Bundled, tag),
            (Source::Managed("1.2.3+cutroom.4".into()), "v1.2.3"),
            (Source::Managed("2.0.0+cutroom.5".into()), "v2.0.0"),
            (Source::Managed("1.2.3+cutroom.4".into()), "v1.2.3"),
            (Source::Bundled, tag),
        ] {
            desktop_fixture(&home, app, source.clone())?;
            let (cmd, lease) = endpoint.editor(&home, root, &profile, None, false, false)?;
            assert!(home.try_exclusive(app)?.is_none());
            assert_eq!(
                Path::new(cmd.get_program()),
                home.binary(app, &source, false).unwrap().canonicalize()?
            );
            let launch_file = cmd
                .get_envs()
                .find(|(k, _)| *k == "CRAFT_VERSIONS_FILE")
                .and_then(|(_, v)| v)
                .unwrap();
            assert_eq!(Path::new(launch_file), path);
            assert_eq!(
                serde_json::from_slice::<Value>(&fs::read(&path)?)?,
                json!({"apps":{(app.slug()):{"Pinned":expected}}})
            );
            assert_eq!(fs::read(&shared)?, b"standalone preferences");
            drop(lease);
            assert!(home.try_exclusive(app)?.is_some());
        }
    }
    for app in APPS {
        let path = root
            .join("editor profiles")
            .join(app.slug())
            .join("cutroom-versions.json");
        let saved: Value = serde_json::from_slice(&fs::read(path)?)?;
        assert_eq!(
            saved["apps"][app.slug()]["Pinned"],
            pins["modules"][app.id()]["tag"]
        );
    }
    Ok(())
}

#[test]
fn invalid_installations_and_unwritable_pins_cannot_start_a_desktop() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let home = ModuleHome::with_bundle(root.join("managed"), root);
    let app = App::Vector;
    fs::write(root.join(app.executable(false)), b"bundled")?;
    let ep = Endpoint::new(app, 12345)?;
    let launch = || ep.editor(&home, root, root, None, true, true);
    desktop_fixture(&home, app, Source::Managed("invalid".into()))?;
    assert!(launch().is_err());
    desktop_fixture(&home, app, Source::Managed("1.2.3+cutroom.4".into()))?;
    fs::remove_file(home.folder(app).join("current"))?;
    assert!(launch().is_err());
    desktop_fixture(&home, app, Source::Removed)?;
    assert!(launch().is_err());
    project::save_json(
        &home.metadata(app),
        &Record {
            disabled: true,
            ..Record::default()
        },
    )?;
    assert!(launch().is_err());
    assert!(!root.join("cutroom-versions.json").exists());
    desktop_fixture(&home, app, Source::Bundled)?;
    fs::create_dir(root.join("cutroom-versions.json"))?;
    assert!(launch().is_err());
    assert!(home.try_exclusive(app)?.is_some());
    Ok(())
}

#[test]
fn photo_probe_only_acknowledges_the_single_software_adapter_notice() -> Result<()> {
    let socket = TcpListener::bind(("127.0.0.1", 0))?;
    let endpoint = Endpoint::new(App::Photo, socket.local_addr()?.port())?;
    // Like a real child, the temporary peer gets its challenge key at launch.
    let launch = endpoint.desktop(Path::new("test-photo"));
    let key = launch
        .get_envs()
        .find(|(name, _)| *name == "PHOTOCRAFT_CONTROL_TOKEN")
        .and_then(|(_, value)| value)
        .unwrap()
        .as_encoded_bytes()
        .to_owned();
    let responder = thread::spawn(move || -> Result<()> {
        let (connection, _) = socket.accept()?;
        connection.set_read_timeout(Some(Duration::from_secs(3)))?;
        let mut peer = BufReader::new(connection);
        let mut client = String::new();
        let server = "bc".repeat(32);
        for method in ["auth.challenge", "auth", "ui.dialog.confirm"] {
            let mut line = String::new();
            peer.read_line(&mut line)?;
            let req: Value = serde_json::from_str(&line)?;
            assert_eq!(req["method"], method);
            let proof = |client: &str, role: &str| {
                let mut mac = Hmac::<Sha256>::new_from_slice(&key).unwrap();
                mac.update(format!("photocraft-control-v1 {role}\n{client}\n{server}").as_bytes());
                hex::encode(mac.finalize().into_bytes())
            };
            let result = match method {
                "auth.challenge" => {
                    client = req["params"]["clientNonce"].as_str().unwrap().to_owned();
                    json!({"serverNonce":server,"serverProof":proof(&client,"server")})
                }
                "auth" => {
                    assert!(req["params"]["proof"] == proof(&client, "client"));
                    json!({"authenticated":true})
                }
                _ => {
                    assert_eq!(req["params"], json!({"dialog":"4711"}));
                    Value::Null
                }
            };
            writeln!(
                peer.get_mut(),
                "{}",
                json!({"id":req["id"],"ok":true,"result":result})
            )?;
        }
        Ok(())
    });
    let mut session = endpoint.session(Duration::from_secs(3))?;
    let notice = json!({
        "gpuFallbackNotice":"No compatible hardware graphics adapter; using software graphics.",
        "perf":{"renderPath":{"current":{"kind":"softwareAdapter"}}},
        "dialogs":[{"id":"4711","key":null,"parent":null,"fields":{"choice":"proceed"}}],
        "dialog":null, "document":{"dirty":false}
    });
    for (pointer, value) in [
        ("/gpuFallbackNotice", json!("Device lost")),
        ("/perf/renderPath/current/kind", json!("hardwareAdapter")),
        ("/document/dirty", json!(true)),
        ("/dialog", json!("saveChanges")),
        ("/dialogs", json!([])),
        ("/dialogs", json!([notice["dialogs"][0], {"id":"2"}])),
        ("/dialogs/0/id", json!("unknown")),
        ("/dialogs/0/id", json!("")),
        ("/dialogs/0/key", json!("saveChanges")),
        ("/dialogs/0/parent", json!("9")),
        ("/dialogs/0/fields/choice", json!("alternate")),
        (
            "/dialogs/0/fields",
            json!({"choice":"proceed","name":"save"}),
        ),
    ] {
        let mut other = notice.clone();
        *other.pointer_mut(pointer).unwrap() = value;
        assert!(
            session.execute(KeepSoftwareGraphics(&other)).is_err(),
            "{pointer}"
        );
    }
    session.execute(KeepSoftwareGraphics(&notice))?;
    responder.join().unwrap()
}

#[test]
fn idle_close_requires_a_complete_clean_document_list() -> Result<()> {
    let folder = tempfile::tempdir()?;
    for app in [App::Vector, App::Photo, App::Animation] {
        let mut session = Session::headless(app, folder.path())?;
        assert_eq!(
            session.saved(&json!({"documents":[{"dirty":false}, {}]})),
            None
        );
        for dirty in [false, true] {
            let docs = json!({"documents":[{"dirty":false}, {"dirty":dirty}]});
            assert_eq!(session.saved(&docs), (app == App::Vector).then_some(!dirty));
        }
        for unknown in [
            json!({}),
            json!({"dirty":false}),
            json!({"documents":[{"dirty":false}, {}]}),
            json!({"documents":[{"dirty":false}, {"dirty":true}]}),
            json!({"documents":[{"dirty":false}], "dialogs":["saveChanges"]}),
        ] {
            assert!(!session.can_suspend(&unknown));
        }
        assert_eq!(
            session.can_suspend(&json!({"documents":[{"dirty":false}, {"dirty":false}]})),
            app == App::Vector
        );
    }
    Ok(())
}

fn blank_inspection(app: App) -> Value {
    match app {
        App::Motion => json!({"window":[960,540], "playing":false, "time":0.0,
            "activeComp":null,"selectedLayers":[]}),
        App::Sound => json!({"window_size":[960,540], "playing":false, "position":0,
            "audio_device":null}),
        _ => json!({}),
    }
}

#[test]
fn mismatched_or_incomplete_control_replies_never_receive_edits() -> Result<()> {
    let motion = blank_inspection(App::Motion);
    let sound = blank_inspection(App::Sound);
    let mut both = motion.clone();
    both.as_object_mut()
        .unwrap()
        .extend(sound.as_object().unwrap().clone());
    for (app, other, field) in [
        (App::Motion, &sound, "selectedLayers"),
        (App::Sound, &motion, "position"),
    ] {
        let mut broken = blank_inspection(app);
        broken[field] = json!("invalid");
        for state in [other.clone(), both.clone(), json!({}), json!(null), broken] {
            for first in [UiInspect, Quit] {
                let socket = TcpListener::bind(("127.0.0.1", 0))?;
                let endpoint = Endpoint::new(app, socket.local_addr()?.port())?;
                let reply = state.clone();
                let responder = thread::spawn(move || -> Result<()> {
                    let (connection, _) = socket.accept()?;
                    connection.set_read_timeout(Some(Duration::from_secs(3)))?;
                    let mut reader = BufReader::new(connection);
                    let mut line = String::new();
                    reader.read_line(&mut line)?;
                    let req: Value = serde_json::from_str(&line)?;
                    assert_eq!(req["method"], "ui.inspect");
                    writeln!(
                        reader.get_mut(),
                        "{}",
                        json!({"id":req["id"],"ok":true,"result":reply})
                    )?;
                    assert_eq!(reader.read_line(&mut line)?, 0, "sent another command");
                    Ok(())
                });
                let mut session = endpoint.session(Duration::from_secs(3))?;
                let refused = session.execute(first).is_err();
                drop(session);
                responder.join().unwrap()?;
                assert!(refused, "{app:?} trusted an incompatible reply");
            }
        }
    }
    Ok(())
}

#[test]
fn control_only_intents_and_per_launch_authentication() -> Result<()> {
    for app in APPS {
        let socket = TcpListener::bind(("127.0.0.1", 0))?;
        let endpoint = Endpoint::new(app, socket.local_addr()?.port())?;
        let mut methods = vec![(
            UiInspect,
            if app == App::Animation {
                "hello"
            } else {
                "ui.inspect"
            },
        )];
        if app == App::Video {
            methods.extend([
                (Elements("tools."), "ui.elements"),
                (Click("tools.Razor"), "ui.click"),
                (Key("V"), "ui.key"),
                (
                    Resize {
                        width: 960.,
                        height: 540.,
                    },
                    "ui.resize",
                ),
            ]);
        }
        if app != App::Animation {
            methods.extend([
                (Screenshot(Path::new("window.png")), "ui.screenshot"),
                (Quit, "app.quit"),
            ]);
        }
        let expected = methods.clone();
        let responder = thread::spawn(move || -> Result<()> {
            let (connection, _) = socket.accept()?;
            connection.set_read_timeout(Some(Duration::from_secs(2)))?;
            let mut reader = BufReader::new(connection);
            let mut credential = None;
            for (_, method) in expected {
                let mut line = String::new();
                reader.read_line(&mut line)?;
                let req: Value = serde_json::from_str(&line)?;
                if app == App::Photo {
                    assert_eq!(req["method"], "auth.challenge");
                    assert!(req.get("token").is_none());
                    assert_eq!(req["params"]["clientNonce"].as_str().unwrap().len(), 64);
                    writeln!(
                        reader.get_mut(),
                        "{}",
                        json!({"id":req["id"],"ok":true,"result":{}})
                    )?;
                    line.clear();
                    assert_eq!(
                        reader.read_line(&mut line)?,
                        0,
                        "Invalid challenges must close the connection"
                    );
                    return Ok(());
                }
                assert_eq!(req["method"], method);
                if matches!(app, App::Video | App::Animation) {
                    let key = req["token"].as_str().unwrap();
                    assert!(key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()));
                    assert!(credential.get_or_insert(key.to_owned()) == key);
                }
                match method {
                    "ui.resize" => assert_eq!(req["params"]["width"], 960.),
                    "ui.click" => assert_eq!(req["params"]["id"], "tools.Razor"),
                    "ui.key" => assert_eq!(req["params"]["key"], "V"),
                    "ui.screenshot" => assert_eq!(req["params"]["path"], "window.png"),
                    _ => (),
                }
                let mut result = if method == "ui.inspect" {
                    blank_inspection(app)
                } else {
                    json!({})
                };
                result["method"] = json!(method);
                writeln!(
                    reader.get_mut(),
                    "{}",
                    json!({"id":req["id"],"ok":true,"result":result})
                )?;
            }
            Ok(())
        });
        let connected = endpoint.connect(Duration::from_secs(2));
        if app == App::Photo {
            assert!(connected.is_err())
        } else {
            let mut session = Session::live(connected?);
            for (op, method) in methods {
                assert_eq!(session.execute(op)?["method"], method);
            }
        }
        responder.join().unwrap()?;
    }
    Ok(())
}

#[test]
fn private_vector_editor_requires_server_proof() -> Result<()> {
    let socket = TcpListener::bind(("127.0.0.1", 0))?;
    let endpoint = Endpoint::new(App::Vector, socket.local_addr()?.port())?;
    let peer = thread::spawn(move || -> Result<()> {
        let (mut socket, _) = socket.accept()?;
        let mut reader = BufReader::new(socket.try_clone()?);
        let mut request = String::new();
        reader.read_line(&mut request)?;
        let value: Value = serde_json::from_str(&request)?;
        assert_eq!(value["method"], "auth.challenge");
        assert!(value.get("token").is_none());
        writeln!(
            socket,
            "{}",
            json!({"id":value["id"],"ok":true,"result":{}})
        )?;
        request.clear();
        assert_eq!(reader.read_line(&mut request)?, 0);
        Ok(())
    });
    assert!(endpoint.session(Duration::from_secs(2)).is_err());
    peer.join().unwrap()?;
    Ok(())
}
