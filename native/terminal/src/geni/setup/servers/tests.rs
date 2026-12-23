//! A pretend script stands in for Node and SSH. Nothing here reaches a
//! server.
use super::*;
use std::time::{Duration, Instant};
use togle_session::server_setup::Problem;

/// Writes a program that prints `lines`, then waits until its input closes.
/// It keeps a note of its arguments and of its end.
fn pretend(folder: &Path, lines: &[&str], stays: bool) -> PathBuf {
    let echo = |line: &&str| {
        if cfg!(windows) {
            format!("echo {line}\r\n")
        } else {
            format!("echo '{line}'\n")
        }
    };
    let lines: String = lines.iter().map(echo).collect();
    if cfg!(windows) {
        let wait = if stays { "findstr \"^\" >nul\r\n" } else { "" };
        let text = format!(
            "@echo off\r\necho %2 %3 %4 %TOGLE_NATIVE_PAIR_ALIAS%>>\"%~dp0runs\"\r\n{lines}{wait}echo done>>\"%~dp0ends\"\r\n"
        );
        let program = folder.join("node.cmd");
        std::fs::write(&program, text).unwrap();
        return program;
    }
    let wait = if stays { "cat >/dev/null\n" } else { "" };
    let text = format!(
        "#!/bin/sh\nhere=$(dirname \"$0\")\necho \"$2 $3 $4 $TOGLE_NATIVE_PAIR_ALIAS\" >>\"$here/runs\"\n{lines}{wait}echo done >>\"$here/ends\"\n"
    );
    let program = folder.join("node");
    std::fs::write(&program, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    program
}

fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn notes(folder: &Path, file: &str) -> Vec<String> {
    let text = std::fs::read_to_string(folder.join(file)).unwrap_or_default();
    text.lines().map(|line| line.trim().to_owned()).collect()
}

fn progress(servers: &Servers, alias: &str) -> Option<Progress> {
    match servers.link(alias) {
        Link::Watching { progress, .. } => Some(progress),
        _ => None,
    }
}

#[test]
fn one_press_connects_a_server_and_closing_the_window_ends_the_connection() {
    let folder = tempfile::tempdir().unwrap();
    let lines = [
        r#"{"state":"connecting"}"#,
        "Building the host on the server",
        r#"{"state":"installing"}"#,
        r#"{"state":"ready"}"#,
    ];
    let program = pretend(folder.path(), &lines, true);
    let ctx = egui::Context::default();
    let launcher = Launcher::pretend(program, Some("watched-already"));
    let mut servers = Servers::pretend(launcher, folder.path());
    assert_eq!(servers.link("my-vps"), Link::Idle);
    assert_eq!(servers.link("watched-already"), Link::Launcher);
    servers.connect("-oProxyCommand=evil", &ctx);
    assert_eq!(servers.names(), ["watched-already"]);
    servers.connect("my-vps", &ctx);
    until("the server is ready", || {
        progress(&servers, "my-vps") == Some(Progress::Ready)
    });
    assert_eq!(servers.names(), ["watched-already", "my-vps"]);
    // The launcher watches its own server, so a second run would only
    // fight over the same ports.
    servers.connect("watched-already", &ctx);
    assert_eq!(
        notes(folder.path(), "runs"),
        ["--watch my-vps --progress my-vps"]
    );
    // It runs on while the page is closed, and ends with the window.
    assert!(notes(folder.path(), "ends").is_empty());
    drop(servers);
    until("the connection ends", || {
        notes(folder.path(), "ends") == ["done"]
    });
}

#[test]
fn a_failure_stays_readable_during_the_next_attempt_and_an_ended_script_can_start_again() {
    let folder = tempfile::tempdir().unwrap();
    let lines = [
        r#"{"state":"connecting"}"#,
        r#"{"state":"failed","reason":"sign_in"}"#,
        r#"{"state":"connecting"}"#,
    ];
    let program = pretend(folder.path(), &lines, false);
    let ctx = egui::Context::default();
    let mut servers = Servers::pretend(Launcher::pretend(program, None), folder.path());
    servers.connect("my-vps", &ctx);
    let failed = |servers: &Servers| {
        let reason = Problem::SignIn;
        servers.link("my-vps")
            == Link::Watching {
                progress: Progress::Failed { reason },
                retries: false,
            }
    };
    until("the script ended", || failed(&servers));
    let lines = [r#"{"state":"busy"}"#];
    pretend(folder.path(), &lines, true);
    servers.connect("my-vps", &ctx);
    until("the second run answers", || {
        progress(&servers, "my-vps").is_some_and(Progress::usable)
    });
    assert_eq!(notes(folder.path(), "runs").len(), 2);
}

#[test]
fn a_server_that_answered_once_connects_again_with_the_next_window() {
    let folder = tempfile::tempdir().unwrap();
    let program = pretend(folder.path(), &[r#"{"state":"ready"}"#], true);
    let ctx = egui::Context::default();
    let open = || Servers::pretend(Launcher::pretend(program.clone(), None), folder.path());
    let mut servers = open();
    servers.connect("first", &ctx);
    servers.connect("second", &ctx);
    servers.remember("first");
    servers.remember("first");
    servers.remember("second");
    let mut next = open();
    next.reopen(&ctx);
    assert_eq!(next.names(), ["first", "second"]);
    next.disconnect("first");
    assert_eq!(next.names(), ["second"]);
    let mut last = open();
    last.reopen(&ctx);
    assert_eq!(last.names(), ["second"]);
    // A changed file never turns into an option for SSH.
    std::fs::write(folder.path().join(FILE), r#"["-oBad", "a b", "fine"]"#).unwrap();
    assert_eq!(saved(folder.path()), ["fine"]);
}

#[test]
fn only_plain_names_from_the_ssh_settings_are_offered() {
    let config = "Host *\n  User me\nHost work-server lab\n\tHostName 10.0.0.1\nHOST = quoted\nHost github.com\nHost !bad web-?\nHostName other\nHost lab\n# Host commented\n";
    assert_eq!(names_in(config), ["work-server", "lab", "quoted"]);
}
