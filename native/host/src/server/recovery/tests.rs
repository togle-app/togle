use super::*;
use crate::{
    cli::{partner::WAKE, recovery},
    local,
    workspace::Workspace,
};
use serde_json::{Value, json};
use std::{env, fs, path::Path, process::Command};
use togle_session::{Action, GroupChange, Reply, TaskAccount, collab, team::Key};

const THREAD: &str = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
const OTHER: &str = "01234567-89ab-cdef-0123-456789abcdef";
const ID: u64 = (1 << 50) + 8;

#[test]
fn original_task_requires_its_verified_thread() -> Result<()> {
    const CHILD: &str = "TOGLE_TEST_LINKED_CODEX";
    let Some(dir) = env::var_os(CHILD) else {
        let root = tempfile::tempdir()?;
        let dir = root.path();
        fs::write(dir.join("isolated"), b"")?;
        let result = Command::new(env::current_exe()?)
            .args([
                "--exact",
                "server::recovery::tests::original_task_requires_its_verified_thread",
                "--nocapture",
            ])
            .env(CHILD, dir)
            .env("TOGLE_NATIVE_DEV_DATA", dir)
            .env("TOGLE_NATIVE_FIND_AGENTS", "0")
            .env("TOGLE_NATIVE_CODEX", dir.join("no-provider.exe"))
            .env("HOME", dir)
            .env("USERPROFILE", dir)
            .env("CODEX_HOME", dir.join("other"))
            .env_remove("TOGLE_NATIVE_UPDATE_GATE")
            .status()?;
        anyhow::ensure!(result.success() && dir.join("done").exists());
        return Ok(());
    };
    let root = Path::new(&dir);
    anyhow::ensure!(root.join("isolated").is_file() && crate::dev_home()? == root);
    let folder = root.join("project");
    let home = root.join("profiles/company/config");
    fs::create_dir_all(&folder)?;
    fs::create_dir_all(&home)?;
    let profile = local::Account::note_for_test(root, Provider::Codex, "company", &home);
    let account = local::account(Provider::Codex, "company")?;
    let binding = cli::ProfileBinding::record(&account)?;
    let start = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis() as i64
        + 10;
    let stamp = |by: i64| {
        chrono::DateTime::from_timestamp_millis(start + by)
            .unwrap()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    };
    let day = chrono::DateTime::from_timestamp_millis(start)
        .unwrap()
        .format("sessions/%Y/%m/%d")
        .to_string();
    let relative = Path::new(&day).join(format!("rollout-local-{THREAD}.jsonl"));
    let file = home.join(&relative);
    fs::create_dir_all(file.parent().unwrap())?;
    let path = |id| root.join(format!("terminal-sessions/{id}.json"));
    fs::create_dir(root.join("terminal-sessions"))?;
    let alias = found::number(Provider::Codex, "company", THREAD);
    let sender = collab::Party {
        key: Key::here(42),
        title: "Agent".into(),
        provider: Provider::Codex,
        computer: "Fixture".into(),
    };
    let request = |n: u64| format!("m-{n:016x}");
    let mut log = vec![
        json!({"type":"session_meta","payload":{"id":THREAD,"session_id":THREAD,"cwd":folder,"source":"cli","thread_source":"user","timestamp":stamp(5000),"history_mode":"paginated"}}),
    ];
    let mut posted = vec![];
    let mut messages = vec![];
    for (i, words) in [
        "Original task. Preserve the exact conversation and do not send these instructions twice. ",
        WAKE,
        WAKE,
    ]
    .iter()
    .enumerate()
    {
        let sent = 6000 + i as i64 * 4000;
        let at = start + sent;
        let id = format!("terminal-{}", i + 1);
        posted.push(json!({"id":id,"at":at}));
        messages.push(
            json!({"user":true,"id":id,"at":at,"delivery":"sent","sender":sender,"text":words}),
        );
        for (kind, delay, words) in [
            ("UserMessage", [186, 170, 168][i], *words),
            ("AgentMessage", 3000, "Completed"),
        ] {
            log.push(json!({"type":"event_msg","timestamp":stamp(sent+delay),"payload":{"thread_id":THREAD,"type":"item_completed","item":{"type":kind,"content":[{"type":"Text","text":words}]}}}));
        }
    }
    let replies:Vec<_>=(1..=5).map(|n|json!({"origin":{"device":collab::SENDER,"request":request(n),"membership":0},"message":format!("tool-{n}")})).collect();
    let got:Vec<_>=(1..=5).map(|n|json!({"message":request(n),"new":true,"from":"Fixture","text":"Not a chat message"})).collect();
    let result = json!({"cursor":10,"sent":[],"received":got});
    let nested = json!([{"type":"text","text":result.to_string()}]);
    log.push(json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","input":"tools.mcp__togle__check_messages({})","call_id":"abc"}}));
    log.push(json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"abc","output":[{"type":"input_text","text":"timing"},{"type":"input_text","text":nested.to_string()}]}}));
    let bytes = log.iter().map(|v| format!("{v}\n")).collect::<String>();
    fs::write(&file, &bytes)?;
    let original = json!({"session":{"id":ID,"pid":0,"folder":folder,"cli":profile,"updated_at":start,"label":"Original"},"binding":OTHER,
        "messages":messages,"draft":{"text":"Do not send","version":3},"delivered_replies":replies,"next":6,"queue":[],
        "progress":{"posted":posted,"cursor":{"key":"","anchor":"","offset":0,"skip":false,"paginated":false}}});
    fs::write(path(ID), original.to_string())?;
    recovery::index_for_test(
        root,
        alias,
        json!({"thread":THREAD,"folder":folder.canonicalize()?,"binding":binding,"rollout":relative,"found":true}),
    )?;
    let display = fs::read(path(alias))?;
    let mut raw: Value = serde_json::from_slice(&display)?;
    raw["messages"][0]["text"] = original["messages"][0]["text"].clone();
    let indexed = display;
    let mut workspace = Workspace::open(root)?;
    workspace.add_agent_task(ID, "Original".into(), TaskAccount::Work)?;
    let mut groups = togle_session::AgentGroups::default();
    groups.archived.insert(alias);
    fs::write(root.join("agent-groups.json"), serde_json::to_vec(&groups)?)?;
    let mut host = Host::new(workspace, root.to_owned())?;
    let proof = host.check_task(ID)?;
    assert_eq!(proof.thread().thread, THREAD);
    let mut scan = Scan::default();
    for _ in 0..16 {
        host.scan_task(ID, &mut scan)?;
    }
    assert!(host.scan_task(ID, &mut scan).is_err() && scan.exhausted());
    assert!(
        host.list_sessions()
            .iter()
            .any(|s| s.id == ID && s.can_resume && s.queued_start)
    );
    assert!(
        host.request(1, Action::ResumeCli { session: alias })
            .is_err()
    );
    assert!(host.in_terminal(root, alias).is_err());
    assert!(host.in_terminal(root, ID).is_err());
    let Reply::Chat(chat) = host.request(1, Action::CodexChat { session: ID })? else {
        panic!()
    };
    assert!(chat.can_resume && chat.queued.is_empty());
    assert_eq!(chat.notice.as_deref(), Some(togle_session::CODEX_VERIFIED));
    assert_eq!(chat.draft.text, "Do not send");
    let version = host.groups.read()?.version;
    let change = |archived| GroupChange::Archive {
        session: ID,
        archived,
    };
    host.request(
        1,
        Action::ChangeAgentGroups {
            version,
            change: change(true),
        },
    )?;
    assert!(host.request(1, Action::ResumeCli { session: ID }).is_err());
    assert!(
        !host
            .list_sessions()
            .iter()
            .any(|row| row.id == ID && row.can_resume)
    );
    let Reply::Chat(chat) = host.request(1, Action::CodexChat { session: ID })? else {
        panic!()
    };
    assert!(!chat.can_resume);
    host.request(
        1,
        Action::ChangeAgentGroups {
            version: version + 1,
            change: change(false),
        },
    )?;
    assert_eq!(fs::read_to_string(path(ID))?, original.to_string());

    let locks = home.join("thread-writer-locks");
    fs::create_dir(&locks)?;
    let held = fs::File::create(locks.join(format!("{THREAD}.lock")))?;
    held.try_lock()?;
    assert!(host.check_task(ID).is_err());
    drop(held);
    let other = file.with_file_name(format!("rollout-duplicate-{OTHER}.jsonl"));
    fs::write(&other, bytes.replace(THREAD, OTHER))?;
    assert!(host.check_task(ID).is_err());
    fs::write(
        &other,
        bytes
            .replace(THREAD, OTHER)
            .replace("\"cli\"", "\"worker\""),
    )?;
    assert!(host.check_task(ID).is_ok());
    for changed in [
        bytes.replace(&request(5), &request(10)),
        bytes.replace("received", "sent_only"),
        bytes.replace("check_messages", "send_message"),
        bytes.replace(&stamp(10170), &stamp(13000)),
        bytes.replace("Original task", "Another task"),
        bytes.replace("instructions twice. ", "instructions twice."),
    ] {
        fs::write(&file, changed)?;
        assert!(host.check_task(ID).is_err());
    }
    fs::remove_file(&file)?;
    assert!(host.check_task(ID).is_err());
    fs::write(&file, &bytes)?;
    fs::write(path(alias), raw.to_string())?;
    assert!(host.check_task(ID).is_err(), "not the indexed display");
    let mut copy: Value = serde_json::from_slice(&indexed)?;
    copy["messages"][1]["text"] = "Independent answer".into();
    fs::write(path(alias), copy.to_string())?;
    assert!(host.check_task(ID).is_err());
    let mut copy: Value = serde_json::from_slice(&indexed)?;
    copy["draft"]["text"] = "Independent".into();
    fs::write(path(alias), copy.to_string())?;
    assert!(host.check_task(ID).is_err());
    fs::write(path(alias), &indexed)?;
    let mut changed = original.clone();
    changed["queue"] = json!([{"id":7,"state":"unconfirmed","text":"Unknown","images":[]}]);
    fs::write(path(ID), changed.to_string())?;
    assert!(host.check_task(ID).is_err());
    // Current builds leave a provisional checkpoint until a verified read.
    let mut pending = original.clone();
    pending["empty_start"] =
        json!({"folder":folder.canonicalize()?,"binding":binding,"asks":true,"pending":true});
    fs::write(path(ID), pending.to_string())?;
    let current = host.check_task(ID)?;
    assert!(host.recovered_start(ID).is_err(), "stale offer");
    current.checkpoint_for_test(root, ID)?;
    assert!(cli::saved_chat(root, ID)?.can_resume);
    pending["empty_start"]["binding"]["generation"] = "changed".into();
    fs::write(path(ID), pending.to_string())?;
    assert!(host.check_task(ID).is_err());
    fs::write(path(ID), original.to_string())?;
    let mut checked = false;
    assert!(
        proof
            .start(root, ID, |where_, who, thread| {
                assert_eq!(where_, home);
                assert_eq!(who, &profile);
                assert_eq!(thread, THREAD);
                checked = true;
                anyhow::bail!("No executable allowed in this test")
            })
            .is_err()
    );
    assert!(checked);
    assert_eq!(fs::read_to_string(path(ID))?, original.to_string());
    proof.checkpoint_for_test(root, ID)?;
    drop(host);
    let mut host = Host::new(Workspace::open(root)?, root.to_owned())?;
    assert!(host.reserved_alias(alias));
    assert!(
        host.request(1, Action::ResumeCli { session: alias })
            .is_err()
    );
    assert!(host.in_terminal(root, alias).is_err());
    assert!(host.groups.read()?.archived.contains(&alias));
    assert_eq!(host.workspace.task_for_agent(ID).unwrap().sessions, [ID]);
    let chat = cli::saved_chat(root, ID)?;
    assert_eq!(chat.messages.len(), 6);
    assert_eq!(chat.delivered_replies.len(), 5);
    assert_eq!(chat.draft.text, "Do not send");
    assert!(chat.can_resume && chat.queued.is_empty());
    assert_eq!(fs::read(path(alias))?, indexed);
    fs::write(root.join("done"), b"")?;
    Ok(())
}
