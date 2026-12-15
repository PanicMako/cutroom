//! Test the JSON-lines framing independently of window availability. The native
//! window and actual input effects are exercised by the embed-check harness.
use anyhow::Result;
use craft_adapter::{APPS, App, Endpoint, Intent::*, Session};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::Path,
    thread,
    time::Duration,
};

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
