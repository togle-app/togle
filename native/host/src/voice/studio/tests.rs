use super::*;
use interprocess::local_socket::ListenerOptions;
use std::io::{BufRead, BufReader};
use std::sync::mpsc;

fn active() -> Value {
    json!({"phase":"on","account":"signed-in","setup":"ready",
           "device":"Togle Microphone","deviceId":"test-input"})
}

fn discovery(dir: &Path, socket: &str) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(
        &mut file,
        &json!({
            "api":1,"product":"Togle Studio","token":"ab".repeat(32),"socket":socket,
            "launch":{"command":"never-run-this","args":[]}
        }),
    )?;
    file.persist(dir.join("link.json"))?;
    Ok(())
}

fn fixture(
    dir: &Path,
    run: impl FnOnce(&mut BufReader<Stream>) + Send + 'static,
) -> Result<thread::JoinHandle<()>> {
    let name = socket_name(dir);
    let listener = ListenerOptions::new()
        .name(name.as_str().to_fs_name::<GenericFilePath>()?)
        .create_sync()?;
    discovery(dir, &name)?;
    Ok(thread::spawn(move || {
        let mut stream = BufReader::new(listener.accept().unwrap());
        run(&mut stream);
    }))
}

fn reply(socket: &mut BufReader<Stream>, method: &str, result: Value) {
    let mut line = String::new();
    socket.read_line(&mut line).unwrap();
    let message: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(message["method"], method);
    if method == "hello" {
        assert_eq!(message["params"]["token"], "ab".repeat(32));
        assert_eq!(message["params"]["client"], "Togle");
    } else {
        assert_eq!(message["params"], Value::Null);
    }
    writeln!(
        socket.get_mut(),
        "{}",
        json!({"id":message["id"],"result":result})
    )
    .unwrap();
    if method == "watch" {
        writeln!(
            socket.get_mut(),
            "{}",
            json!({"event":"state", "data":active()})
        )
        .unwrap();
    }
}

fn hello() -> Value {
    json!({"api":1,"product":"Togle Studio","callSession":true})
}

fn unexpected_launch() -> Result<()> {
    panic!("a running Studio must not be relaunched")
}

#[test]
fn a_meeting_waits_for_sign_in_and_the_driver_and_watches_until_disconnect() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (stop, wait) = mpsc::channel();
    let server = fixture(dir.path(), move |socket| {
        reply(socket, "hello", hello());
        reply(
            socket,
            "state",
            json!({"accountPending":true, "account":"signed-out"}),
        );
        reply(
            socket,
            "state",
            json!({"account":"signed-in", "phase":"off"}),
        );
        reply(socket, "call.begin", json!({"phase":"starting"}));
        reply(socket, "state", active());
        reply(socket, "watch", json!(true));
        wait.recv_timeout(Duration::from_secs(4)).unwrap();
        let mut next = active();
        next["deviceId"] = json!("replaced-input");
        // An event can span reads, including the terminating newline.
        write!(socket.get_mut(), "{{\"event\":\"state\",\"data\":").unwrap();
        thread::sleep(POLL);
        writeln!(socket.get_mut(), "{next}}}").unwrap();
        // Dropping a call never issues a global stop.
        assert!(matches!(socket.read(&mut [0u8; 256]), Ok(0) | Err(_)));
    })?;
    let mut call = Call::open(dir.path(), || false, unexpected_launch)?;
    assert_eq!(call.device_id(), "test-input");
    call.check(Duration::ZERO)?;
    assert!(
        call.check(Duration::from_secs(3))
            .unwrap_err()
            .to_string()
            .contains("No audio")
    );
    stop.send(())?;
    let until = Instant::now() + Duration::from_secs(3);
    while call.check(Duration::ZERO).is_ok() {
        assert!(Instant::now() < until);
        thread::sleep(POLL);
    }
    drop(call);
    server.join().unwrap();
    Ok(())
}

#[test]
fn incompatible_or_unavailable_studio_never_receives_a_start_request() -> Result<()> {
    for (greeting, state, message) in [
        (
            json!({"api":1,"product":"Togle Studio"}),
            None,
            "Update Togle Studio",
        ),
        (hello(), Some(json!({"account":"signed-out"})), "sign in"),
        (
            hello(),
            Some(json!({"account":"signed-in","setup":"missing"})),
            "installing",
        ),
        (
            hello(),
            Some(json!({"account":"signed-in","setup":"restart"})),
            "installing",
        ),
    ] {
        let dir = tempfile::tempdir()?;
        let server = fixture(dir.path(), move |socket| {
            reply(socket, "hello", greeting);
            if let Some(status) = state {
                reply(socket, "state", status);
            }
            assert!(matches!(socket.read(&mut [0u8; 256]), Ok(0) | Err(_)));
        })?;
        let error = Call::open(dir.path(), || false, unexpected_launch)
            .err()
            .unwrap();
        assert!(error.to_string().contains(message), "{error}");
        server.join().unwrap();
    }
    Ok(())
}

#[test]
fn cancelling_a_pending_start_releases_the_connection_without_waiting_for_studio() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (sent, pending) = mpsc::channel();
    let server = fixture(dir.path(), move |socket| {
        reply(socket, "hello", hello());
        reply(
            socket,
            "state",
            json!({"phase":"off","account":"signed-in"}),
        );
        let mut request = String::new();
        socket.read_line(&mut request).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&request).unwrap()["method"],
            "call.begin"
        );
        sent.send(()).unwrap();
        assert!(matches!(socket.read(&mut [0u8; 256]), Ok(0) | Err(_)));
    })?;
    let error = Call::open(dir.path(), || pending.try_recv().is_ok(), unexpected_launch)
        .err()
        .unwrap();
    assert!(error.to_string().contains("cancelled"));
    server.join().unwrap();
    Ok(())
}

#[test]
fn cancellation_interrupts_startup_and_only_the_installed_app_can_launch() -> Result<()> {
    let dir = tempfile::tempdir()?;
    assert!(Call::open(dir.path(), || true, unexpected_launch).is_err());
    let launched = std::cell::Cell::new(false);
    let error = Call::open(
        dir.path(),
        || launched.get(),
        || {
            launched.set(true);
            Ok(())
        },
    )
    .err()
    .unwrap();
    assert!(launched.get());
    assert!(error.to_string().contains("cancelled"));
    discovery(dir.path(), "another-socket")?;
    assert!(Call::open(dir.path(), || false, unexpected_launch).is_err());
    fs::write(dir.path().join("link.json"), vec![b' '; LIMIT + 1])?;
    assert!(descriptor(dir.path()).is_err());
    Ok(())
}

#[test]
fn a_watch_must_still_describe_the_clean_microphone() {
    for (property, value) in [
        ("phase", json!("off")),
        ("phase", json!("error")),
        ("device", json!("Microphone")),
        ("account", json!("signed-out")),
        ("setup", json!("missing")),
        ("deviceId", json!("")),
        ("deviceId", Value::Null),
    ] {
        let mut state = active();
        state[property] = value;
        assert!(require_active(&state).is_err());
    }
}

#[test]
fn cold_start_recovers_even_if_an_old_descriptor_survived_a_crash() -> Result<()> {
    for stale in [false, true] {
        let dir = tempfile::tempdir()?;
        if stale {
            discovery(dir.path(), &socket_name(dir.path()))?;
        }
        let mut server = None;
        let call = Call::open(
            dir.path(),
            || false,
            || {
                server = Some(fixture(dir.path(), |socket| {
                    reply(socket, "hello", hello());
                    reply(
                        socket,
                        "state",
                        json!({"phase":"off","account":"signed-in"}),
                    );
                    reply(socket, "call.begin", active());
                    reply(socket, "watch", json!(true));
                    assert!(matches!(socket.read(&mut [0u8; 256]), Ok(0) | Err(_)));
                })?);
                Ok(())
            },
        )?;
        assert_eq!(call.device_id(), "test-input");
        drop(call);
        server.expect("Studio was launched").join().unwrap();
    }
    Ok(())
}

#[test]
fn a_queued_sign_out_is_seen_before_another_audio_block() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (send, wait) = mpsc::channel();
    let (queued, ready) = mpsc::channel();
    let server = fixture(dir.path(), move |socket| {
        reply(socket, "hello", hello());
        reply(socket, "state", active());
        reply(socket, "call.begin", active());
        reply(socket, "watch", json!(true));
        wait.recv_timeout(Duration::from_secs(4)).unwrap();
        let mut signed_out = active();
        signed_out["account"] = json!("signed-out");
        let packet = format!(
            "{}\n{}\n",
            json!({"event":"state","data":active()}),
            json!({"event":"state","data":signed_out})
        );
        socket.get_mut().write_all(packet.as_bytes()).unwrap();
        queued.send(()).unwrap();
        assert!(matches!(socket.read(&mut [0u8; 256]), Ok(0) | Err(_)));
    })?;
    let mut call = Call::open(dir.path(), || false, unexpected_launch)?;
    send.send(())?;
    ready.recv_timeout(Duration::from_secs(4))?;
    assert!(call.check(Duration::ZERO).is_err());
    drop(call);
    server.join().unwrap();
    Ok(())
}

#[test]
fn a_device_change_during_watch_setup_prevents_opening_the_input() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let server = fixture(dir.path(), move |socket| {
        reply(socket, "hello", hello());
        reply(socket, "state", active());
        reply(socket, "call.begin", active());
        let mut line = String::new();
        socket.read_line(&mut line).unwrap();
        let request: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(request["method"], "watch");
        writeln!(
            socket.get_mut(),
            "{}",
            json!({"id":request["id"],"result":true})
        )
        .unwrap();
        // The snapshot doesn't have to arrive with the acknowledgement.
        thread::sleep(Duration::from_millis(80));
        let mut next = active();
        next["deviceId"] = json!("a-different-input");
        writeln!(
            socket.get_mut(),
            "{}",
            json!({"event":"state", "data":next})
        )
        .unwrap();
        assert!(matches!(socket.read(&mut [0u8; 256]), Ok(0) | Err(_)));
    })?;
    assert!(Call::open(dir.path(), || false, unexpected_launch).is_err());
    server.join().unwrap();
    Ok(())
}

// Only tests can look up a simulated profile this way. No host build reads a
// test environment variable or starts a program from a fixture.
impl Call {
    pub(in crate::voice) fn from_test_profile(dir: &Path) -> Result<Self> {
        ensure!(
            dir.is_absolute() && dir.join("studio-fixture").is_file(),
            "Invalid test profile"
        );
        let connection = Self::open(dir, || false, unexpected_launch)?;
        ensure!(
            connection.device_id() == "test-input",
            "Unexpected test input"
        );
        Ok(connection)
    }
}
