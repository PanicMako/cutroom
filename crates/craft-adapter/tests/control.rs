//! Test the JSON-lines framing independently of window availability. The native
//! window and actual input effects are exercised by the embed-check harness.
use anyhow::Result;
use craft_adapter::{APPS, App, Endpoint, Intent::*, Session};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    thread,
    time::Duration,
};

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
                writeln!(
                    reader.get_mut(),
                    "{}",
                    json!({"id":req["id"],"ok":true,"result":{"method":method}})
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
