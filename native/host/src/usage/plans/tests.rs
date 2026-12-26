//! Made-up accounts, and a program that answers from the files in them. The
//! real Claude Code never starts here.
use super::super::{Meter, Reading};
use super::*;
use crate::workspace;
use std::fs;
use tempfile::TempDir;
use togle_session::{AgentProfile, ProfileUsage, Usage};

const NOW: u64 = 1_790_000_000;

fn program(folder: &Path) -> PathBuf {
    let program = folder.join(format!("limits{}", std::env::consts::EXE_SUFFIX));
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/claude-limits.rs");
    let built = Command::new(std::env::var_os("RUSTC").unwrap_or("rustc".into()))
        .arg("--edition=2024")
        .arg(source)
        .arg("-o")
        .arg(&program)
        .status()
        .unwrap();
    assert!(built.success());
    program
}

/// An account folder whose program answers like this.
fn account(root: &TempDir, name: &str, method: &str, limits: &Value) -> PathBuf {
    let home = root.path().join(name);
    fs::create_dir_all(&home).unwrap();
    let status = json!({"loggedIn": method != "none", "authMethod": method});
    // The program writes it over several lines.
    let status = serde_json::to_string_pretty(&status).unwrap();
    fs::write(home.join("status.json"), status).unwrap();
    let reply = |id: &str, limits: &Value| {
        json!({"type": "control_response", "response": {"subtype": "success", "request_id": id,
            "response": {"rate_limits": limits, "session": {"total_cost_usd": 0}}}})
    };
    let other = reply("other", &json!({"five_hour": {"utilization": 99}}));
    let start = json!({"type": "system", "subtype": "init"});
    let text = format!(
        "{start}\nnot a record\n{other}\n{}\n",
        reply("usage", limits)
    );
    fs::write(home.join("answer.jsonl"), text).unwrap();
    home
}

fn both() -> Value {
    json!({"five_hour": {"utilization": 33.6, "resets_at": "2026-09-21T16:00:00.250+02:00"},
        "seven_day": {"utilization": 7, "resets_at": NOW + 90_000},
        "seven_day_opus": {"utilization": 55, "resets_at": null}})
}

fn asked(home: &Path) -> String {
    fs::read_to_string(home.join("asked.txt")).unwrap_or_default()
}

fn wait(plans: &mut Plans) {
    let until = Instant::now() + Duration::from_secs(60);
    while plans.worker.is_some() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
        plans.take_in();
    }
    assert!(plans.worker.is_none());
}

#[test]
fn a_subscription_tells_both_limits_without_a_turn_hooks_or_servers() -> Result<()> {
    let root = tempfile::tempdir()?;
    let program = program(root.path());
    let home = account(&root, "home", "claude.ai", &both());
    let limits = limits(&program, &home)?;
    let shown: Vec<_> = limits
        .windows
        .iter()
        .map(|window| (window.duration_mins, window.used_percent, window.resets_at))
        .collect();
    let five = DateTime::parse_from_rfc3339("2026-09-21T14:00:00Z")?.timestamp() as u64;
    assert_eq!(
        shown,
        [
            (Some(300), 34, Some(five)),
            (Some(10_080), 7, Some(NOW + 90_000))
        ]
    );
    let asked = asked(&home);
    let lines: Vec<_> = asked.lines().collect();
    assert_eq!(lines.len(), 3, "{asked}");
    assert_eq!(lines[0], "auth status --json");
    for words in [
        "--no-session-persistence",
        "--strict-mcp-config",
        "--tools  --settings",
        r#"{"disableAllHooks":true}"#,
    ] {
        assert!(lines[1].contains(words), "{words}");
    }
    let request: Value = serde_json::from_str(lines[2])?;
    assert_eq!(request["type"], "control_request");
    let what = json!({"subtype": "get_usage", "skip_behaviors": true});
    assert_eq!(request["request"], what);
    Ok(())
}

#[test]
fn an_account_without_a_subscription_is_never_asked_for_limits() -> Result<()> {
    let root = tempfile::tempdir()?;
    let program = program(root.path());
    for method in ["none", "api_key", "third_party"] {
        let home = account(&root, method, method, &both());
        let limits = limits(&program, &home)?;
        assert!(limits.windows.is_empty() && limits.account.is_none());
        assert_eq!(asked(&home), "auth status --json\n");
    }
    // It could not read them now. That is no answer.
    let home = account(&root, "away", "claude.ai", &Value::Null);
    assert!(limits(&program, &home).is_err());
    fs::write(home.join("status.json"), "What?")?;
    assert!(limits(&program, &home).is_err());
    Ok(())
}

#[test]
fn a_program_that_hangs_or_floods_is_ended() -> Result<()> {
    let root = tempfile::tempdir()?;
    let program = program(root.path());
    let home = account(&root, "home", "claude.ai", &both());
    let started = Instant::now();
    fs::write(home.join("silent"), "")?;
    assert!(output(&program, &home, &["-p"], "", Duration::from_secs(1)).is_err());
    fs::remove_file(home.join("silent"))?;
    fs::write(home.join("endless"), "")?;
    assert!(output(&program, &home, &["-p"], "", Duration::from_secs(30)).is_err());
    assert!(started.elapsed() < Duration::from_secs(25));
    // Nothing of it runs on, so its file can go.
    fs::remove_file(&program)?;
    Ok(())
}

#[test]
fn the_last_figures_stay_until_the_next_ones_come() -> Result<()> {
    let root = tempfile::tempdir()?;
    let one = account(&root, "one", "claude.ai", &both());
    let two = account(&root, "two", "api_key", &both());
    let known = vec![("one".to_owned(), one.clone()), ("two".to_owned(), two)];
    let mut plans = Plans {
        scripted: Some((program(root.path()), known)),
        ..Plans::default()
    };
    let used = |plans: &Plans, id: &str, now: u64| -> Vec<u16> {
        let windows = plans.windows(id, now);
        windows.iter().map(|window| window.used_percent).collect()
    };
    assert!(plans.ask(None));
    assert!(used(&plans, "one", NOW).is_empty());
    wait(&mut plans);
    assert_eq!(used(&plans, "one", 0), [34, 7]);
    assert!(used(&plans, "two", 0).is_empty());
    // One limit starts again before the other.
    assert_eq!(used(&plans, "one", NOW + 80_000), [7]);
    // Someone who looks again soon gets the same answer.
    assert!(!plans.ask(None) && !plans.ask(Some("one")) && !plans.ask(Some("two")));
    assert_eq!(asked(&one).lines().count(), 3);

    // The next question gets no answer.
    fs::write(one.join("answer.jsonl"), "")?;
    let now = Instant::now();
    plans.accounts.get_mut("one").unwrap().next = now;
    assert!(plans.ask(Some("one")));
    assert_eq!(used(&plans, "one", 0), [34, 7]);
    wait(&mut plans);
    assert_eq!(used(&plans, "one", 0), [34, 7]);
    assert!(!plans.ask(Some("one")), "a failure waits for a while");
    let plan = plans.accounts.get_mut("one").unwrap();
    plan.read = now.checked_sub(LASTS);
    if plan.read.is_some() {
        assert!(used(&plans, "one", 0).is_empty());
    }

    // The person signed out.
    plans.keep("one".into(), Ok(Limits::default()), now);
    assert!(used(&plans, "one", 0).is_empty());
    Ok(())
}

#[test]
fn whoever_looks_at_the_panel_or_a_conversation_gets_the_limits() -> Result<()> {
    let root = tempfile::tempdir()?;
    let soon = workspace::now() + 3600;
    let left = |used: u16| json!({"utilization": used, "resets_at": soon});
    let limits = json!({"five_hour": left(34), "seven_day": left(7)});
    let home = account(&root, "home", "claude.ai", &limits);
    let counted = |provider| ProfileUsage {
        provider,
        name: "Team".into(),
        weekly_tokens: Some(5),
        partial: false,
        limits: Vec::new(),
        session_costs: Vec::new(),
        account: None,
    };
    let reading = Reading {
        profiles: vec![
            ("team".into(), counted(Provider::Codex)),
            ("team".into(), counted(Provider::Claude)),
        ],
        ..Reading::default()
    };
    let mut meter = Meter {
        ready: Some((Instant::now(), reading)),
        plans: Plans {
            scripted: Some((program(root.path()), vec![("team".into(), home.clone())])),
            ..Plans::default()
        },
        ..Meter::default()
    };
    // Geni reads the same report and starts nothing.
    assert!(!meter.report().pending);
    assert!(meter.plans.worker.is_none());
    assert!(meter.look().pending);
    wait(&mut meter.plans);
    let report = meter.look();
    assert!(!report.pending);
    let limits: Vec<_> = report.profiles.iter().map(|row| row.limits.len()).collect();
    assert_eq!(limits, [0, 2]);

    let mut usage = Usage::default();
    let mut profile = AgentProfile {
        provider: Provider::Codex,
        id: "team".into(),
        name: "Team".into(),
    };
    meter.complete(&mut usage, &profile);
    assert!(usage.primary.is_none());
    profile.provider = Provider::Claude;
    meter.complete(&mut usage, &profile);
    let minutes = [usage.primary, usage.secondary].map(|limit| limit.unwrap().duration_mins);
    assert_eq!(minutes, [Some(300), Some(10_080)]);
    assert_eq!(asked(&home).lines().count(), 3);
    Ok(())
}

#[test]
fn a_time_can_be_a_date_or_a_number() {
    let at = |value: Value| moment(&value);
    assert_eq!(at(json!(NOW)), Some(NOW));
    assert_eq!(at(json!(NOW * 1000 + 400)), Some(NOW));
    assert_eq!(at(json!("2026-09-21T14:13:20+00:00")), Some(NOW));
    for nothing in [
        Value::Null,
        json!(0),
        json!(-5),
        json!("soon"),
        json!("1960-01-01T00:00:00Z"),
    ] {
        assert_eq!(at(nothing), None);
    }
    let id = session_id().unwrap();
    assert_eq!(id.len(), 36);
    assert_eq!(&id[14..15], "4");
    let over = windows(&json!({"five_hour": {"utilization": 104.2}, "seven_day": {}}));
    assert_eq!(over.len(), 1);
    assert_eq!((over[0].used_percent, over[0].resets_at), (100, None));
}
