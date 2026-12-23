use super::*;
use std::io::Write;

const ID: &str = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
const JAN_2: i64 = 1_735_776_000; // 2025-01-02, UTC

#[test]
fn limits_use_only_the_latest_account_windows_from_the_current_scan() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("sessions/2025/01/01");
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("rollout-2025-01-01-{ID}.jsonl"));
    let reading = |hour, id, percent| {
        format!(
            "{}\n",
            serde_json::json!({
                "type": "event_msg", "timestamp": format!("2025-01-01T{hour:02}:00:00Z"),
                "payload": {"type":"token_count", "info":null, "rate_limits":{
                    "limit_id":id,
                    "primary":{"used_percent":percent,"window_minutes":300,"resets_at":JAN_2+100},
                    "secondary":{"used_percent":55.0,"window_minutes":10080,"resets_at":JAN_2}
                }}
            })
        )
    };
    fs::write(
        &path,
        reading(22, "codex", 84.6) + &reading(21, "codex", 32.0) + &reading(23, "other", 99.0),
    )?;
    let mut index = Index::default();
    let mut budget = 1_000_000;
    assert_eq!(
        index.read(Provider::Codex, root.path(), JAN_2, &mut budget),
        (None, false)
    );
    let windows = index.limits(root.path(), JAN_2);
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].used_percent, 85);
    assert_eq!(windows[0].duration_mins, Some(300));
    assert!(
        index
            .limits(&root.path().join("elsewhere"), JAN_2)
            .is_empty()
    );
    index.read(Provider::Codex, root.path(), JAN_2 + 100, &mut budget);
    assert!(index.limits(root.path(), JAN_2 + 100).is_empty());
    fs::remove_file(path)?;
    index.read(Provider::Codex, root.path(), JAN_2 + 1, &mut budget);
    assert!(index.limits(root.path(), JAN_2 + 1).is_empty());
    Ok(())
}

fn codex_line(hour: u8, total: u64, last: u64) -> String {
    format!(
        "{}\n",
        serde_json::json!({
            "type":"event_msg","timestamp":format!("2025-01-01T{hour:02}:00:00Z"),
            "payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":total},"last_token_usage":{"total_tokens":last}}}
        })
    )
}

#[test]
fn codex_counts_deltas_across_forks_and_handles_partial_lines() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("sessions/2025/01/01");
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("rollout-2025-01-01-{ID}.jsonl"));
    let mut rows = format!(
        "{}\n",
        serde_json::json!({
            "type":"session_meta","timestamp":"2025-01-01T02:00:00Z",
            "payload":{"id":ID,"forked_from_id":"parent"}
        })
    );
    rows.push_str(&codex_line(1, 900, 900));
    rows.push_str(&codex_line(3, 1300, 140));
    rows.push_str(&codex_line(4, 1300, 140));
    rows.push_str(codex_line(5, 1400, 110).trim_end());
    fs::write(&path, &rows)?;
    let mut index = Index::default();
    let mut budget = 10_000_000;
    assert_eq!(
        index.read(Provider::Codex, root.path(), JAN_2, &mut budget),
        (Some(140), false)
    );
    let before = budget;
    fs::OpenOptions::new()
        .append(true)
        .open(&path)?
        .write_all(b"\n")?;
    assert_eq!(
        index.read(Provider::Codex, root.path(), JAN_2, &mut budget),
        (Some(240), false)
    );
    assert!(before - budget < rows.len() as u64);
    fs::write(&path, codex_line(8, 80, 20))?;
    assert_eq!(
        index.read(Provider::Codex, root.path(), JAN_2, &mut budget),
        (Some(80), false)
    );
    let archived = root.path().join("archived_sessions");
    fs::create_dir_all(&archived)?;
    fs::copy(&path, archived.join(path.file_name().unwrap()))?;
    assert_eq!(
        index.read(Provider::Codex, root.path(), JAN_2, &mut budget),
        (Some(80), false)
    );
    assert_eq!(
        index.read(Provider::Codex, root.path(), JAN_2 + WEEK, &mut budget),
        (Some(0), false)
    );
    Ok(())
}

#[test]
fn claude_deduplicates_helpers_repeated_blocks_and_cache_tokens() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let project = root.path().join("projects/a");
    let helpers = project.join(ID).join("subagents");
    fs::create_dir_all(&helpers)?;
    let line = |id: &str, session: &str, output: u64| {
        format!(
            "{}\n",
            serde_json::json!({
                "type":"assistant","timestamp":"2025-01-01T03:00:00Z","sessionId":session,
                "message":{"id":id,"usage":{"input_tokens":3,"output_tokens":output,"cache_read_input_tokens":30,"cache_creation_input_tokens":8}}
            })
        )
    };
    fs::write(
        project.join(format!("{ID}.jsonl")),
        line("a", ID, 1) + &line("x", "other", 100),
    )?;
    fs::write(
        helpers.join("agent-abc.jsonl"),
        line("a", ID, 4) + &line("b", ID, 5),
    )?;
    fs::write(helpers.join("ignore.jsonl"), line("ignored", ID, 99))?;
    let mut index = Index::default();
    let mut budget = 10_000_000;
    assert_eq!(
        index.read(Provider::Claude, root.path(), JAN_2, &mut budget),
        (Some(91), false)
    );
    assert!(index.read(Provider::Claude, root.path(), JAN_2, &mut 0).1);
    index.prune(JAN_2 + 601);
    assert!(index.files.is_empty());
    Ok(())
}

#[test]
fn scan_budget_resumes_after_the_last_complete_record() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("sessions");
    fs::create_dir_all(&dir)?;
    let first = codex_line(1, 500, 500);
    let second = codex_line(2, 900, 400);
    fs::write(
        dir.join(format!("rollout-test-{ID}.jsonl")),
        first.clone() + &second,
    )?;
    let mut index = Index::default();
    let mut budget = first.len() as u64 + 2;
    assert_eq!(
        index.read(Provider::Codex, root.path(), JAN_2, &mut budget),
        (None, true)
    );
    budget = second.len() as u64;
    assert_eq!(
        index.read(Provider::Codex, root.path(), JAN_2, &mut budget),
        (Some(900), false)
    );
    assert_eq!(budget, 0);
    Ok(())
}

#[test]
#[cfg(feature = "geni-api")]
fn automatic_work_needs_fresh_subscription_evidence_after_sign_in() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("sessions/2025/01/01");
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("rollout-2025-01-01-{ID}.jsonl"));
    let rate = |stamp: &str, plan: &str| {
        format!(
            "{}\n",
            serde_json::json!({
                "timestamp": stamp, "type":"event_msg",
                "payload": {"type":"token_count", "rate_limits":{
                    "limit_id":"codex", "plan_type":plan,
                    "primary":{"used_percent": 24, "resets_at":JAN_2+900},
                    "secondary":{"used_percent": 76, "resets_at":JAN_2+60}
                }}
            })
        )
    };
    fs::write(&path, rate("2025-01-01T23:59:00Z", "plus"))?;
    let mut index = Index::default();
    let mut budget = 10_000;
    index.read(Provider::Codex, root.path(), JAN_2, &mut budget);
    let signed_in = Some((JAN_2 - 120) * 1000);
    let latest = index.latest(root.path(), JAN_2).unwrap();
    let quota = |at, login| latest.left(at, login);
    assert_eq!(quota(JAN_2, signed_in), (Some(24), true));
    assert_eq!(quota(JAN_2, None), (Some(24), false));
    assert_eq!(quota(JAN_2, Some(JAN_2 * 1000)), (Some(24), false));
    assert_eq!(quota(JAN_2 + 61, signed_in), (Some(76), false));
    assert_eq!(quota(JAN_2 + 300, signed_in), (Some(76), false));
    let mut file = fs::OpenOptions::new().append(true).open(path)?;
    write!(file, "{}", rate("2025-01-02T00:00:00Z", "unknown"))?;
    index.read(Provider::Codex, root.path(), JAN_2 + 1, &mut budget);
    assert!(index.latest(root.path(), JAN_2).is_none());
    let latest = index.latest(root.path(), JAN_2 + 1).unwrap();
    assert_eq!(latest.left(JAN_2 + 1, signed_in), (Some(24), false));
    Ok(())
}
