//! Checks that read through an app of the profile, from the schedule to the
//! report. Codex, the accounts and the letters are made up, and the test runs
//! in a process of its own.
use super::*;
use crate::{
    github::tests::pretend,
    server::asked_by,
    workspace::{self, Workspace},
};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};
use togle_session::{
    Action, InboxUpdateRef, JobRun, ScheduledJob, ServiceRows,
    source_links::{LinkChoice, SourceLink},
};

const CHILD: &str = "TOGLE_TEST_APP_CHILD";
const TESTS: &str = "server::jobs::app_reading::tests";
const GMAIL: &str = "connector_2128aebfecb84f64a069897515042a44";
const CALENDAR: &str = "connector_947e0d954944416db111db556030eea6";
const PROFILE: &str = r#"sandbox_mode = "danger-full-access"
[features]
plugins = true
hooks = true
shell_tool = true
[mcp_servers.files]
command = "server"
"#;

#[test]
fn a_check_reads_only_the_chosen_account_through_its_app() -> Result<()> {
    apart(
        "a_check_reads_only_the_chosen_account_through_its_app",
        |rig| {
            mail(rig)?;
            verified_before(rig)?;
            calendar(rig)?;
            tools_keep_no_history(rig)
        },
    )
}

/// A list is whole only when the app says that nothing follows and the report
/// leaves none of it out.
#[test]
fn a_list_that_may_be_cut_is_not_called_whole() -> Result<()> {
    apart("a_list_that_may_be_cut_is_not_called_whole", |rig| {
        cut_calendar(rig)?;
        cut_mail(rig)
    })
}

#[test]
fn no_call_goes_out_that_cant_name_the_chosen_account() -> Result<()> {
    apart(
        "no_call_goes_out_that_cant_name_the_chosen_account",
        unnamed_call,
    )
}

#[test]
fn only_a_server_for_the_service_keeps_a_check_off_the_app() -> Result<()> {
    apart(
        "only_a_server_for_the_service_keeps_a_check_off_the_app",
        other_servers,
    )
}

/// Runs a test in a process of its own, beside a made-up Codex.
fn apart(name: &str, exercise: fn(&mut Rig) -> Result<()>) -> Result<()> {
    if let Some(root) = env::var_os(CHILD) {
        let root = PathBuf::from(root);
        ensure!(env::var_os("TOGLE_NATIVE_DEV_DATA").as_deref() == Some(root.as_os_str()));
        ensure!(root.join("isolated-test").is_file());
        let folder = root.join("Project");
        fs::create_dir(&folder)?;
        let codex = PathBuf::from(env::var_os("TOGLE_NATIVE_CODEX").context("No Codex")?);
        let mut rig = Rig {
            host: Host::new(Workspace::open(&root)?, root.clone())?,
            place: codex.parent().context("No folder")?.to_owned(),
            folder: folder.canonicalize()?,
        };
        app_server(&rig);
        exercise(&mut rig)?;
        fs::write(root.join("completed"), b"")?;
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("data");
    fs::create_dir(&root)?;
    fs::write(root.join("isolated-test"), b"")?;
    let codex = pretend(dir.path(), "pretend-codex-app");
    let status = Command::new(env::current_exe()?)
        .args(["--exact", &format!("{TESTS}::{name}"), "--nocapture"])
        .env(CHILD, &root)
        .env("TOGLE_NATIVE_DEV_DATA", &root)
        .env("TOGLE_NATIVE_CODEX", codex)
        .env("TOGLE_NATIVE_FIND_AGENTS", "0")
        .env("TOGLE_NATIVE_SHARE_ALL", "0")
        .env_remove("TOGLE_NATIVE_SHARED_FOLDER")
        .status()?;
    ensure!(status.success() && root.join("completed").exists());
    Ok(())
}

struct Rig {
    host: Host,
    /// The folder of the made-up Codex.
    place: PathBuf,
    folder: PathBuf,
}

impl Rig {
    /// What the made-up app server says to one request.
    fn says(&self, name: &str, result: Value) {
        let answers = self.place.join("answers");
        fs::create_dir_all(&answers).unwrap();
        fs::write(answers.join(format!("{name}.json")), result.to_string()).unwrap();
    }

    fn profile(&self, name: &str, settings: &str) -> Result<AgentProfile> {
        let profile = local::save(Provider::Codex, None, name)?;
        let home = local::home(Provider::Codex, &profile.id)?;
        fs::write(home.join("auth.json"), b"{}")?;
        fs::write(home.join("config.toml"), settings)?;
        Ok(profile)
    }

    fn connect(&mut self, profile: AgentProfile, service: Service) -> Result<u64> {
        let folder = self.folder.clone();
        let workspace = &mut self.host.workspace;
        let job = workspace.connect_service(profile, service, folder, true, workspace::now())?;
        Ok(job.id)
    }

    fn job(&self, id: u64) -> ScheduledJob {
        let jobs = self.host.workspace.scheduled_jobs(0).jobs;
        jobs.into_iter().find(|job| job.id == id).unwrap()
    }

    /// Runs the check by hand. What the made-up Codex noted starts over.
    fn run(&mut self, id: u64) -> Result<JobRun> {
        for file in [
            "asked.jsonl",
            "app-words.txt",
            "exec-words.txt",
            "question.txt",
        ] {
            let _ = fs::remove_file(self.place.join(file));
        }
        let version = self.job(id).version;
        self.host
            .dispatch_job(id, version, workspace::now(), false, None)?;
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            self.host.tick_jobs();
            let run = self.job(id).latest.context("No run")?;
            if !run.state.active() {
                return Ok(run);
            }
            ensure!(Instant::now() < until, "The check did not end");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn noted(&self, file: &str) -> String {
        fs::read_to_string(self.place.join(file)).unwrap_or_default()
    }

    fn asked(&self) -> Vec<Value> {
        let lines = self.noted("asked.jsonl");
        lines
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn methods(&self) -> Vec<String> {
        let asked = self.asked();
        let methods = asked.iter().filter_map(|line| line["method"].as_str());
        methods.map(str::to_owned).collect()
    }

    /// Each tool that Togle called, with its arguments.
    fn calls(&self) -> Vec<(String, Value)> {
        let asked = self.asked().into_iter();
        asked
            .filter(|line| line["method"] == "mcpServer/tool/call")
            .map(|line| {
                let params = &line["params"];
                assert_eq!(params["server"], "codex_apps");
                let tool = params["tool"].as_str().unwrap().to_owned();
                (tool, params["arguments"].clone())
            })
            .collect()
    }

    fn state(&mut self, id: u64) -> Option<SourceLink> {
        self.host.listed_jobs().source_links.remove(&id)
    }

    /// The choices that wait for the person.
    fn offer(&mut self, id: u64) -> (String, Vec<LinkChoice>, bool) {
        match self.state(id) {
            Some(SourceLink::Choose { offer, choices }) => (offer, choices, false),
            Some(SourceLink::Changed { offer, choices }) => (offer, choices, true),
            other => panic!("Nothing to choose: {other:?}"),
        }
    }

    fn choose(&mut self, id: u64, name: &str) -> Result<()> {
        let (offer, choices, _) = self.offer(id);
        let choice = choices.iter().find(|choice| choice.name == name);
        let key = choice.context("No such choice")?.key.clone();
        let version = self.job(id).version;
        let reply = self.host.choose_source_link(id, version, &offer, &key)?;
        let Reply::SourceLink(Some(SourceLink::Bound { name: bound })) = reply else {
            anyhow::bail!("Not bound: {reply:?}");
        };
        ensure!(bound == name);
        Ok(())
    }

    /// The check ends with these words and calls no tool.
    fn refuses(&mut self, id: u64, words: &str) -> Result<()> {
        let run = self.run(id)?;
        assert_eq!(run.state, JobState::Failed, "{run:?}");
        let notice = run.notice.unwrap_or_default();
        assert!(notice.contains(words), "{notice}");
        assert!(self.calls().is_empty(), "{:?}", self.calls());
        assert!(self.noted("question.txt").is_empty());
        Ok(())
    }
}

fn link(id: &str, address: &str) -> Value {
    json!({"link_id": format!("link-{id}"), "link_name": id, "profile_id": format!("prof-{id}"),
        "profile_name": id, "profile_email": address})
}

/// A tool as the catalog lists it.
fn tool(name: &str, connector: &str, reads: bool, takes: &[&str], links: &[Value]) -> Value {
    let properties: serde_json::Map<String, Value> = takes
        .iter()
        .map(|name| ((*name).to_owned(), json!({})))
        .collect();
    let required: Vec<_> = takes.iter().filter(|name| **name == "link_id").collect();
    json!({
        "name": name,
        "title": name.rsplit('.').next(),
        "inputSchema": {"type": "object", "properties": properties, "required": required},
        "annotations": {"readOnlyHint": reads, "destructiveHint": !reads},
        "_meta": {"connector_id": connector, "link_accounts": links},
    })
}

fn catalog(rig: &Rig, connector: &str, tools: Vec<Value>) {
    let summaries: Vec<_> = tools
        .iter()
        .map(|tool| {
            json!({"name": tool["title"], "title": tool["title"],
                "isReadOnly": tool["annotations"]["readOnlyHint"], "isEnabled": true})
        })
        .collect();
    let tools: serde_json::Map<String, Value> = tools
        .into_iter()
        .map(|tool| (tool["name"].as_str().unwrap().to_owned(), tool))
        .collect();
    rig.says(
        "app_read",
        json!({"apps": [{"id": connector, "toolSummaries": summaries}]}),
    );
    rig.says(
        "mcpServerStatus_list",
        json!({"data": [{"name": "codex_apps", "tools": tools}], "nextCursor": null}),
    );
}

/// Gmail with these mailboxes, and tools that write or belong elsewhere.
fn gmail(rig: &Rig, links: &[Value]) {
    let search = ["query", "max_results", "link_id"];
    let tools = vec![
        tool("gmail.search_emails", GMAIL, true, &search, links),
        tool("gmail.get_profile", GMAIL, true, &["link_id"], links),
        tool("gmail.send_email", GMAIL, false, &["link_id"], links),
        tool("drive.search_files", "connector_other", true, &search, &[]),
    ];
    catalog(rig, GMAIL, tools);
}

fn settings(rig: &Rig, apps: Value) {
    let off = json!({"hooks": false, "plugins": false, "shell_tool": false});
    let servers = json!({"files": {"command": "server", "enabled": false}});
    rig.says(
        "config_read",
        json!({"config": {"features": off, "mcp_servers": servers, "apps": apps}}),
    );
}

fn app_server(rig: &Rig) {
    rig.says("initialize", json!({"userAgent": "made-up"}));
    rig.says("configRequirements_read", json!({"requirements": null}));
    settings(rig, Value::Null);
    rig.says("thread_start", json!({"thread": {"id": "thread-1"}}));
    let apps = [GMAIL, CALENDAR, "connector_other"];
    let apps: Vec<_> = apps
        .iter()
        .map(|id| json!({"id": id, "enabled": true}))
        .collect();
    rig.says("app_installed", json!({"apps": apps}));
}

fn signed_in_as(rig: &Rig, address: &str) {
    rig.says(
        "call_gmail.get_profile",
        json!({"content": [], "structuredContent": {"email": address}}),
    );
}

/// The report of the agent, which tries to name the account itself.
fn reports(rig: &Rig, result: Value) {
    rig.says(
        "report",
        json!({"jsonrpc": "2.0", "id": "@ID@", "result": result}),
    );
}

fn letters(rig: &Rig) {
    let letter = json!({"id": "m1", "thread_id": "t1", "from": "Ada <ada@example.org>",
        "to": "me@example.org", "subject": "Invoice", "snippet": "Please send the invoice.",
        "body": "THE WHOLE BODY", "link_id": "link-home"});
    let long = json!({"id": "m2", "subject": "Long", "body": "y".repeat(5_000),
        "parts": ["z".repeat(5_000)]});
    rig.says(
        "call_gmail.search_emails",
        json!({"content": [], "structuredContent": {"emails": [letter, long]}}),
    );
    reports(
        rig,
        json!({"tenantId": "somebody-else", "items": [
            {"threadId": "t1", "tenantId": "somebody-else", "title": "Invoice", "next": "Reply"}
        ]}),
    );
}

/// Seconds from now, as apps and reports write a time.
fn at(seconds: i64) -> String {
    let time = chrono::DateTime::from_timestamp(workspace::now() + seconds, 0).unwrap();
    time.to_rfc3339()
}

/// Events an hour apart, from the first to this one.
fn events(count: i64) -> Vec<Value> {
    (1..=count)
        .map(|n| {
            json!({"id": format!("e{n}"), "title": format!("Meeting {n}"),
                "start": at(3_600 * n), "end": at(3_600 * n + 1_800)})
        })
        .collect()
}

/// A calendar check of the one connection, which the person confirmed.
fn confirmed_calendar(rig: &mut Rig) -> Result<u64> {
    let takes = ["time_min", "time_max", "calendar_id", "max_results"];
    let one = [link("cal", "work@example.org")];
    let search = tool(
        "google_calendar.search_events",
        CALENDAR,
        true,
        &takes,
        &one,
    );
    let list = tool(
        "google_calendar.list_calendars",
        CALENDAR,
        true,
        &["max_results"],
        &[],
    );
    catalog(rig, CALENDAR, vec![search, list]);
    let calendars = json!([{"id": "work@example.org", "primary": true}]);
    rig.says(
        "call_google_calendar.list_calendars",
        json!({"content": [], "structuredContent": {"calendars": calendars}}),
    );
    reports(rig, json!({"events": []}));
    let profile = rig.profile("Dates", "")?;
    let job = rig.connect(profile, Service::Calendar)?;
    rig.run(job)?;
    rig.choose(job, "work@example.org")?;
    Ok(job)
}

/// Whether the calendar report of a check calls itself whole, after the app
/// answered this and the agent listed these.
fn whole(rig: &mut Rig, job: u64, answer: Value, listed: Vec<Value>) -> Result<bool> {
    rig.says("call_google_calendar.search_events", answer);
    reports(rig, json!({ "events": listed }));
    let run = rig.run(job)?;
    assert_eq!(run.state, JobState::Finished, "{run:?}");
    let report = rig.host.workspace.service_report(job);
    let ServiceRows::Calendar { complete, .. } = report[0].rows else {
        anyhow::bail!("No calendar");
    };
    Ok(complete)
}

fn cut_calendar(rig: &mut Rig) -> Result<()> {
    let job = confirmed_calendar(rig)?;
    let fields = |found: Value| json!({"content": [], "structuredContent": found});
    let text = |found: Value| json!({"content": [{"type": "text", "text": found.to_string()}]});
    let all = |count| json!({"events": events(count), "next_page_token": null});
    assert!(whole(rig, job, fields(all(2)), events(2))?);
    assert!(whole(rig, job, text(all(2)), events(2))?);
    // A report holds 32 events, and the app gave 40.
    assert!(!whole(rig, job, fields(all(40)), events(32))?);
    // The agent left one out.
    assert!(!whole(rig, job, fields(all(2)), events(1))?);
    // Another page follows, also where the answer came as a text.
    let more = json!({"events": events(2), "next_page_token": "page-2"});
    assert!(!whole(rig, job, fields(more.clone()), events(2))?);
    assert!(!whole(rig, job, text(more), events(2))?);
    // Nothing says that no page follows.
    let silent = json!({"events": events(2)});
    assert!(!whole(rig, job, fields(silent), events(2))?);
    assert!(!whole(rig, job, fields(json!({"events": []})), events(0))?);
    // A list under a name that Togle doesn't know can't be counted.
    let odd = json!({"entries": events(2), "next_page_token": null});
    assert!(!whole(rig, job, fields(odd), events(2))?);
    // A cancelled event is left out and doesn't count.
    let mut two = events(2);
    two[1]["status"] = json!("cancelled");
    let cancelled = json!({"events": two, "next_page_token": ""});
    assert!(whole(rig, job, fields(cancelled), events(1))?);
    Ok(())
}

/// A mail report has no mark for a part, so the run says it in words.
fn cut_mail(rig: &mut Rig) -> Result<()> {
    gmail(rig, &[link("home", "home@example.org")]);
    signed_in_as(rig, "home@example.org");
    letters(rig);
    let profile = rig.profile("Mail", "")?;
    let job = rig.connect(profile, Service::Email)?;
    rig.refuses(job, "Choose which mailbox")?;
    rig.choose(job, "home@example.org")?;
    let letter = json!({"id": "m1", "subject": "Invoice", "snippet": "Please send it."});
    for (next, part) in [
        (Some(json!(null)), false),
        (Some(json!("page-2")), true),
        (None, true),
    ] {
        let mut found = json!({"emails": [letter]});
        if let Some(next) = next {
            found["next_page_token"] = next;
        }
        rig.says(
            "call_gmail.search_emails",
            json!({"content": [], "structuredContent": found}),
        );
        let run = rig.run(job)?;
        assert_eq!(run.state, JobState::Finished, "{run:?}");
        let notice = run.notice.unwrap_or_default();
        assert_eq!(notice.contains("may not have read all"), part, "{notice}");
    }
    Ok(())
}

fn unnamed_call(rig: &mut Rig) -> Result<()> {
    let search = ["query", "max_results", "link_id"];
    let without = |rig: &Rig, links: &[Value]| {
        let tools = vec![
            tool("gmail.search_emails", GMAIL, true, &search, links),
            tool("gmail.get_profile", GMAIL, true, &[], links),
        ];
        catalog(rig, GMAIL, tools);
    };
    let both = [
        link("work", "work@example.org"),
        link("home", "home@example.org"),
    ];
    without(rig, &both);
    // What the account says that Codex takes when none is named.
    signed_in_as(rig, "home@example.org");
    letters(rig);
    let profile = rig.profile("Work", "")?;
    let job = rig.connect(profile, Service::Email)?;
    rig.refuses(job, "Choose which mailbox")?;
    rig.choose(job, "home@example.org")?;
    rig.refuses(job, "can’t be told which one")?;
    // With one mailbox the call can't reach another.
    without(rig, &both[1..]);
    let run = rig.run(job)?;
    assert_eq!(run.state, JobState::Finished, "{run:?}");
    assert_eq!(rig.calls()[0], ("gmail.get_profile".to_owned(), json!({})));
    Ok(())
}

fn other_servers(rig: &mut Rig) -> Result<()> {
    // Verified through a mail server, which is gone now. A browser server stays.
    let profile = rig.profile("Moved", "[mcp_servers.mail]\ncommand = \"server\"\n")?;
    let home = local::home(Provider::Codex, &profile.id)?;
    let job = rig.connect(profile, Service::Email)?;
    reports(
        rig,
        json!({"tenantId": "prof-home", "items": [{"title": "Old", "next": "Read"}]}),
    );
    let run = rig.run(job)?;
    assert_eq!(run.state, JobState::Finished, "{run:?}");
    assert!(rig.asked().is_empty(), "The mail server is used");
    let browser = "[mcp_servers.browser]\ncommand = \"b\"\n";
    fs::write(home.join("config.toml"), browser)?;
    gmail(rig, &[link("home", "home@example.org")]);
    signed_in_as(rig, "home@example.org");
    letters(rig);
    let run = rig.run(job)?;
    assert_eq!(run.state, JobState::Finished, "{run:?}");
    let called: Vec<_> = rig.calls().into_iter().map(|(tool, _)| tool).collect();
    assert_eq!(called, ["gmail.get_profile", "gmail.search_emails"]);

    // The run said that it read through a server whose name tells nothing. The
    // check stays with that one, while it is on.
    let mail = "[mcp_servers.mail]\ncommand = \"a\"\n";
    let bridge = "[mcp_servers.bridge]\ncommand = \"b\"\n";
    let profile = rig.profile("Noted", &format!("{mail}{bridge}"))?;
    let home = local::home(Provider::Codex, &profile.id)?;
    let noted = rig.connect(profile, Service::Email)?;
    let calls = rig.place.join("answers").join("calls.jsonl");
    let call = json!({"type": "item.completed", "item": {"id": "item_0",
        "type": "mcp_tool_call", "server": "bridge", "status": "completed"}});
    fs::write(&calls, format!("{call}\n"))?;
    reports(rig, json!({"tenantId": "bridged", "items": []}));
    let run = rig.run(noted)?;
    assert_eq!(run.state, JobState::Finished, "{run:?}");
    fs::remove_file(calls)?;
    fs::write(home.join("config.toml"), bridge)?;
    let run = rig.run(noted)?;
    assert_eq!(run.state, JobState::Finished, "{run:?}");
    assert!(rig.asked().is_empty(), "The noted server is used");
    fs::write(
        home.join("config.toml"),
        format!("{bridge}enabled = false\n"),
    )?;
    rig.refuses(noted, "Choose which mailbox")?;

    // Where there is no such app, a check that a server verified before any
    // note goes on there, whatever the server is called.
    let profile = rig.profile("Before", mail)?;
    let home = local::home(Provider::Codex, &profile.id)?;
    let before = rig.connect(profile, Service::Email)?;
    let run = rig.run(before)?;
    assert_eq!(run.state, JobState::Finished, "{run:?}");
    fs::write(home.join("config.toml"), browser)?;
    rig.says("app_installed", json!({"apps": []}));
    let run = rig.run(before)?;
    assert_eq!(run.state, JobState::Finished, "{run:?}");
    assert!(rig.calls().is_empty());
    assert!(rig.noted("question.txt").contains("matching MCP service"));
    // A check that nothing verified is told what to do.
    let profile = rig.profile("Unrelated", browser)?;
    let unrelated = rig.connect(profile, Service::Email)?;
    rig.refuses(unrelated, "or add a mail server to the profile")?;
    // With no server and no app there is nothing to read through.
    let profile = rig.profile("Bare", "")?;
    let bare = rig.connect(profile, Service::Email)?;
    rig.refuses(bare, "has no Gmail app")
}

fn mail(rig: &mut Rig) -> Result<()> {
    let both = [
        link("work", "work@example.org"),
        link("home", "home@example.org"),
    ];
    gmail(rig, &both);
    signed_in_as(rig, "home@example.org");
    letters(rig);
    let profile = rig.profile("Work", PROFILE)?;
    let job = rig.connect(profile, Service::Email)?;

    // Two mailboxes, so the person says which one, and nothing is read.
    rig.refuses(job, "Choose which mailbox this check reads")?;
    let (offer, choices, changed) = rig.offer(job);
    let names: Vec<_> = choices.iter().map(|choice| choice.name.as_str()).collect();
    assert_eq!(names, ["work@example.org", "home@example.org"]);
    assert!(!changed);
    let shown = serde_json::to_string(&rig.host.listed_jobs().source_links)?;
    assert!(
        !shown.contains("link-") && !shown.contains("prof-"),
        "{shown}"
    );
    // The new connection still waits for its first report.
    assert!(rig.job(job).enable_on_success);
    let version = rig.job(job).version;
    let key = &choices[1].key;
    assert!(
        rig.host
            .choose_source_link(job, version, "old", key)
            .is_err()
    );
    assert!(
        rig.host
            .choose_source_link(job, version + 1, &offer, key)
            .is_err()
    );
    // An agent can't choose for the person.
    assert!(!asked_by::an_agent_may(&Action::ChooseSourceLink {
        job,
        version,
        offer,
        key: key.clone(),
    }));
    rig.choose(job, "home@example.org")?;

    // The app server asks to run a command and to have the person answer.
    let asks = concat!(
        r#"{"id":901,"method":"item/commandExecution/requestApproval","params":{}}"#,
        "\n",
        r#"{"id":902,"method":"mcpServer/elicitation/request","params":{}}"#,
        "\n",
    );
    fs::write(rig.place.join("answers").join("asks.jsonl"), asks)?;
    let run = rig.run(job)?;
    let asked = rig.asked();
    for id in [901, 902] {
        let said = asked.iter().find(|line| line["id"] == id);
        let said = said.context("No answer to the app server")?;
        assert_eq!(said["error"]["message"], "Togle grants nothing");
        assert!(said.get("result").is_none());
    }
    fs::remove_file(rig.place.join("answers").join("asks.jsonl"))?;
    assert_eq!(run.state, JobState::Finished, "{run:?}");
    // The wait for the choice didn't cancel the plan to repeat.
    assert!(rig.job(job).enabled);
    // The report belongs to the chosen account, whatever the agent says.
    let scope = crate::services::account_scope(Service::Email, job);
    let claimed = crate::services::digest(&scope, "somebody-else");
    assert_ne!(rig.host.workspace.service_account(job), Some(&*claimed));
    let report = rig.host.workspace.service_report(job);
    let ServiceRows::Inbox { items } = &report[0].rows else {
        anyhow::bail!("No mail");
    };
    assert_eq!(items[0].title, "Invoice");
    // Only the two tools that read, and only the chosen mailbox.
    let search = json!({"link_id": "link-home", "max_results": 20,
        "query": "newer_than:14d in:inbox"});
    let expected = [
        (
            "gmail.get_profile".to_owned(),
            json!({"link_id": "link-home"}),
        ),
        ("gmail.search_emails".to_owned(), search),
    ];
    assert_eq!(rig.calls(), expected);
    let methods = [
        "initialize",
        "initialized",
        "configRequirements/read",
        "config/read",
        "thread/start",
        "app/installed",
        "app/read",
        "mcpServerStatus/list",
        "mcpServer/tool/call",
        "mcpServer/tool/call",
    ];
    assert_eq!(rig.methods(), methods);
    // The app server starts without everything else that acts.
    let words = rig.noted("app-words.txt").replace('\t', " ");
    for part in [
        "app-server --disable shell_tool",
        "features.plugins=false",
        "features.hooks=false",
        "mcp_servers.files.enabled=false",
        r#"sandbox_mode="read-only""#,
        r#"approval_policy="never""#,
    ] {
        assert!(words.contains(part), "{part} in {words}");
    }
    assert!(!words.contains("features.apps"), "{words}");
    // The agent of the check holds nothing, and gets no more than it needs.
    let words = rig.noted("exec-words.txt").replace('\t', " ");
    for part in [
        "--sandbox read-only --ephemeral",
        "--disable shell_tool",
        "features.apps=false",
        "features.plugins=false",
        "features.hooks=false",
        "mcp_servers.files.enabled=false",
    ] {
        assert!(words.contains(part), "{part} in {words}");
    }
    let question = rig.noted("question.txt");
    assert!(question.contains("Please send the invoice."));
    for hidden in ["THE WHOLE BODY", "me@example.org", "link-", "prof-"] {
        assert!(!question.contains(hidden), "{hidden} in {question}");
    }
    assert!(!question.contains(&"y".repeat(700)));
    assert!(!question.contains(&"z".repeat(700)));

    answers_as_text(rig, job)?;

    // The mailbox says that it is another one.
    signed_in_as(rig, "stranger@example.org");
    let run = rig.run(job)?;
    assert_eq!(run.state, JobState::Failed);
    assert!(run.notice.unwrap_or_default().contains("connections"));
    let called: Vec<_> = rig.calls().into_iter().map(|(tool, _)| tool).collect();
    assert_eq!(called, ["gmail.get_profile"]);
    assert!(rig.offer(job).2);
    signed_in_as(rig, "home@example.org");
    // The connection belongs to another account now.
    gmail(rig, &[link("home", "other@example.org")]);
    rig.refuses(job, "The connections of this profile changed.")?;
    let (_, choices, changed) = rig.offer(job);
    assert!(changed && choices.len() == 1);
    gmail(rig, &both);

    refusals(rig, job, &both)
}

/// Each reason not to call, in words.
fn refusals(rig: &mut Rig, job: u64, both: &[Value]) -> Result<()> {
    let app = |tools: Value| json!({ GMAIL: tools });
    let apps = app(json!({"tools": {"search_emails": {"enabled": false}}}));
    settings(rig, apps);
    rig.refuses(job, "turn off the Gmail tool")?;
    settings(rig, app(json!({"default_tools_enabled": false})));
    rig.refuses(job, "turn off the Gmail tool")?;
    settings(rig, app(json!({"default_tools_approval_mode": "prompt"})));
    rig.refuses(job, "ask for your approval")?;
    settings(rig, app(json!({"enabled": false})));
    rig.refuses(job, "Gmail is turned off")?;
    // The person's rules can allow this one tool and nothing else.
    let narrow = json!({"_default": {"enabled": false}, GMAIL: {"enabled": true,
        "default_tools_enabled": false, "tools": {"search_emails": {"enabled": true}}}});
    settings(rig, narrow);
    let run = rig.run(job)?;
    assert_eq!(run.state, JobState::Finished, "{run:?}");
    let called: Vec<_> = rig.calls().into_iter().map(|(tool, _)| tool).collect();
    // The tool that says who is signed in is not allowed, so it isn't called.
    assert_eq!(called, ["gmail.search_emails"]);
    settings(rig, Value::Null);

    let search = ["query", "max_results", "link_id"];
    catalog(
        rig,
        GMAIL,
        vec![tool("gmail.send_email", GMAIL, false, &search, both)],
    );
    rig.refuses(job, "doesn’t have the tool that Togle needs")?;
    catalog(
        rig,
        GMAIL,
        vec![tool("gmail.search_emails", GMAIL, false, &search, both)],
    );
    rig.refuses(job, "couldn’t confirm that the Gmail tool only reads")?;
    catalog(
        rig,
        GMAIL,
        vec![tool(
            "gmail.search_emails",
            "connector_other",
            true,
            &search,
            both,
        )],
    );
    rig.refuses(job, "couldn’t confirm that the Gmail tool only reads")?;
    let folder = ["query", "max_results", "link_id", "folder"];
    let mut odd = tool("gmail.search_emails", GMAIL, true, &folder, both);
    odd["inputSchema"]["required"] = json!(["link_id", "folder"]);
    catalog(rig, GMAIL, vec![odd]);
    signed_in_as(rig, "home@example.org");
    rig.refuses(job, "asks for something Togle doesn’t know")?;
    gmail(rig, both);

    rig.says("app_installed", json!({"apps": []}));
    rig.refuses(job, "Togle couldn’t identify an MCP server for mail")?;
    let notice = rig.job(job).latest.and_then(|run| run.notice);
    assert!(notice.unwrap_or_default().contains("has no Gmail app"));
    app_server(rig);
    rig.says(
        "configRequirements_read",
        json!({"requirements": {"featureRequirements": {}}}),
    );
    rig.refuses(job, "Your organization manages")?;
    assert!(!rig.methods().contains(&"thread/start".to_owned()));
    app_server(rig);
    rig.says("config_read", json!({"config": {"features": {}}}));
    rig.refuses(job, "couldn’t turn off this profile’s other tools")?;
    app_server(rig);

    // A Codex that can't be asked about apps. The chosen mailbox is not read
    // another way, and a check without a choice goes as it did before.
    fs::remove_file(rig.place.join("answers").join("initialize.json"))?;
    rig.refuses(job, "couldn’t ask Codex about the Gmail app")?;
    let profile = rig.profile("Older", "")?;
    let older = rig.connect(profile, Service::Email)?;
    let run = rig.run(older)?;
    assert_eq!(run.state, JobState::Finished, "{run:?}");
    assert!(rig.calls().is_empty());
    assert!(rig.noted("question.txt").contains("matching MCP service"));
    app_server(rig);
    Ok(())
}

/// JSON that comes as a text is read and trimmed like named fields. Words that
/// are no JSON reach neither the agent nor a history.
fn answers_as_text(rig: &mut Rig, job: u64) -> Result<()> {
    let letter = json!({"emails": [{"id": "m3", "subject": "As text", "to": "me@example.org",
        "snippet": "Sent as a text.", "body": "THE WHOLE BODY", "link_id": "link-home"}]});
    let text = |said: String| json!({"content": [{"type": "text", "text": said}]});
    let wrapped = json!({"content": [], "structuredContent": {"result": letter.to_string()}});
    for answer in [text(letter.to_string()), wrapped] {
        rig.says("call_gmail.search_emails", answer);
        let run = rig.run(job)?;
        assert_eq!(run.state, JobState::Finished, "{run:?}");
        let question = rig.noted("question.txt");
        assert!(question.contains("Sent as a text."), "{question}");
        for hidden in ["THE WHOLE BODY", "me@example.org", "link-", "\\\""] {
            assert!(!question.contains(hidden), "{hidden} in {question}");
        }
    }
    let prose = "From Ada: THE WHOLE BODY";
    let in_fields = json!({"content": [], "structuredContent": prose});
    let no_text = json!({"content": [{"type": "resource_link", "uri": "mail://m3"}]});
    for answer in [text(prose.into()), in_fields, no_text] {
        rig.says("call_gmail.search_emails", answer);
        let run = rig.run(job)?;
        assert_eq!(run.state, JobState::Failed, "{run:?}");
        let notice = run.notice.unwrap_or_default();
        assert!(notice.contains("Togle can’t trim"), "{notice}");
        assert!(!notice.contains("THE WHOLE BODY"), "{notice}");
        // No agent started, so there is no conversation that could keep it.
        assert!(rig.noted("exec-words.txt").is_empty());
        assert!(rig.noted("question.txt").is_empty());
    }
    letters(rig);
    Ok(())
}

/// Reports from a server of the profile, and then the server is gone.
fn verified_before(rig: &mut Rig) -> Result<()> {
    let server = "[mcp_servers.mail]\ncommand = \"server\"\n";
    for (name, earlier, asks) in [("Same", "prof-home", false), ("Other", "prof-else", true)] {
        let profile = rig.profile(name, server)?;
        let home = local::home(Provider::Codex, &profile.id)?;
        let job = rig.connect(profile, Service::Email)?;
        let old = json!({"title": "Old", "next": "Read", "threadId": "t1"});
        reports(rig, json!({"tenantId": earlier, "items": [old]}));
        let run = rig.run(job)?;
        assert_eq!(run.state, JobState::Finished, "{run:?}");
        assert!(rig.asked().is_empty(), "The server of the profile is used");
        fs::write(home.join("config.toml"), "")?;
        gmail(rig, &[link("home", "home@example.org")]);
        signed_in_as(rig, "home@example.org");
        letters(rig);
        let verified = rig.host.workspace.service_account(job).unwrap().to_owned();
        if asks {
            // Another account than the verified one is never taken silently.
            rig.refuses(job, "Choose which mailbox")?;
            assert_eq!(rig.host.workspace.service_account(job), Some(&*verified));
            let report = rig.host.workspace.service_report(job).remove(0);
            let done = InboxUpdateRef {
                job,
                checked_at: report.updated_at,
                published_run: report.published_run,
                index: 0,
                version: 0,
            };
            rig.host.workspace.set_inbox_handled(done, true)?;
            rig.choose(job, "home@example.org")?;
            // Only the way to the account changes, so what is saved stays.
            let report = rig.host.workspace.service_report(job).remove(0);
            let ServiceRows::Inbox { items } = &report.rows else {
                bail!("No mail");
            };
            assert!(items[0].handled);
        }
        let run = rig.run(job)?;
        assert_eq!(run.state, JobState::Finished, "{run:?}");
        let now = rig.host.workspace.service_account(job).unwrap();
        assert_eq!(now == verified, !asks);
        assert_eq!(
            rig.state(job),
            Some(SourceLink::Bound {
                name: "home@example.org".into()
            })
        );
        if asks {
            // Another account takes nothing over from the one before.
            gmail(rig, &[link("next", "next@example.org")]);
            signed_in_as(rig, "next@example.org");
            rig.refuses(job, "The connections of this profile changed.")?;
            rig.choose(job, "next@example.org")?;
            assert!(rig.host.workspace.service_report(job).is_empty());
        }
    }
    Ok(())
}

fn calendar(rig: &mut Rig) -> Result<()> {
    let takes = ["time_min", "time_max", "calendar_id", "max_results"];
    let tools = |links: &[Value]| {
        let search = tool(
            "google_calendar.search_events",
            CALENDAR,
            true,
            &takes,
            links,
        );
        let list = tool(
            "google_calendar.list_calendars",
            CALENDAR,
            true,
            &["max_results"],
            &[],
        );
        vec![search, list]
    };
    let one = [link("cal", "work@example.org")];
    catalog(rig, CALENDAR, tools(&one));
    let primary = |rig: &Rig, address: &str| {
        let calendars = json!([{"id": "team@group.example.org"},
            {"id": address, "primary": true}]);
        rig.says(
            "call_google_calendar.list_calendars",
            json!({"content": [], "structuredContent": {"calendars": calendars}}),
        );
    };
    primary(rig, "work@example.org");
    let at = |seconds: i64| {
        let time = chrono::DateTime::from_timestamp(workspace::now() + seconds, 0).unwrap();
        time.to_rfc3339()
    };
    let event = json!({"id": "e1", "title": "Standup", "start": at(3_600), "end": at(5_400),
        "attendees": ["someone@example.org"], "description": "Secret agenda"});
    rig.says(
        "call_google_calendar.search_events",
        json!({"content": [], "structuredContent": {"events": [event]}}),
    );
    reports(
        rig,
        json!({"events": [{"id": "e1", "title": "Standup", "start": at(3_600), "end": at(5_400)}]}),
    );
    let profile = rig.profile("Dates", "")?;
    let job = rig.connect(profile, Service::Calendar)?;

    // One connection, read once to learn whose it is, and then confirmed.
    let run = rig.run(job)?;
    assert!(run.notice.unwrap_or_default().contains("calendar account"));
    let called: Vec<_> = rig.calls().into_iter().map(|(tool, _)| tool).collect();
    assert_eq!(called, ["google_calendar.list_calendars"]);
    rig.choose(job, "work@example.org")?;
    let run = rig.run(job)?;
    assert_eq!(run.state, JobState::Finished, "{run:?}");
    let search = rig.calls().pop().unwrap();
    assert_eq!(search.0, "google_calendar.search_events");
    assert_eq!(search.1["calendar_id"], "work@example.org");
    assert!(search.1.get("link_id").is_none());
    let question = rig.noted("question.txt");
    assert!(question.contains("Standup"));
    for hidden in ["someone@example.org", "Secret agenda"] {
        assert!(!question.contains(hidden), "{hidden} in {question}");
    }

    // Another account signed in since.
    primary(rig, "other@example.org");
    let run = rig.run(job)?;
    assert!(run.notice.unwrap_or_default().contains("connections"));
    assert_eq!(rig.calls().len(), 1);
    assert!(rig.noted("question.txt").is_empty());
    // Two connections that no call could name.
    let two = [
        link("cal", "work@example.org"),
        link("second", "home@example.org"),
    ];
    catalog(rig, CALENDAR, tools(&two));
    rig.refuses(job, "has more than one account")?;
    // No primary calendar says whose it is.
    catalog(rig, CALENDAR, tools(&one));
    rig.says(
        "call_google_calendar.list_calendars",
        json!({"content": [], "structuredContent": {"calendars": [{"id": "a@example.org"}]}}),
    );
    let run = rig.run(job)?;
    assert!(
        run.notice
            .unwrap_or_default()
            .contains("can’t tell which account")
    );
    assert_eq!(rig.calls().len(), 1);
    Ok(())
}

/// A run whose agent holds tools keeps no conversation, because its history
/// would hold all that they return.
fn tools_keep_no_history(rig: &mut Rig) -> Result<()> {
    let tools: &'static [&'static str] = &["search_threads"];
    for (rights, kept) in [
        (Rights::Reading(tools), false),
        (Rights::Reading(&[]), true),
    ] {
        let profile = rig.profile(if kept { "Kept" } else { "Unkept" }, "")?;
        let _ = fs::remove_file(rig.place.join("exec-words.txt"));
        reports(rig, json!({"items": []}));
        let folder = rig.folder.clone();
        let id = rig.host.cli_ids.reserve()?;
        let mut batch = crate::cli::Batch::new(id, profile, folder, 1, "Check".into(), true)?;
        batch.keep_conversation(None)?;
        batch.send("\"jsonrpc\":\"2.0\",\"id\":\"1\"".into(), rights)?;
        let until = Instant::now() + Duration::from_secs(60);
        while batch.poll()?.is_none() {
            ensure!(Instant::now() < until, "The run did not end");
            std::thread::sleep(Duration::from_millis(20));
        }
        let words = rig.noted("exec-words.txt");
        // Both print their events. Only the run without tools is kept.
        assert!(words.contains("--json"), "{words}");
        assert_eq!(words.contains("--ephemeral"), !kept, "{words}");
        assert_eq!(batch.conversation().is_some(), kept);
    }
    Ok(())
}
