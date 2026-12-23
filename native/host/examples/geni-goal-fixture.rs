//! Disposable, local-only Ask Geni and Inbox peer for reach-live.mjs.
//! Build with cargo build -p togle-native-host --example geni-goal-fixture.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::{env, fs, io::Write, path::PathBuf};
use tungstenite::{WebSocket, accept};
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};

fn request(wire: &mut WebSocket<UnixStream>, method: &str) -> Result<Value> {
    let packet: Value = serde_json::from_str(&wire.read()?.into_text()?)?;
    ensure!(packet["method"] == method, "Unexpected fixture method");
    Ok(packet)
}

fn send(wire: &mut WebSocket<UnixStream>, data: Value) -> Result<()> {
    wire.send(data.to_string().into())?;
    Ok(())
}

fn inbox_reply(root: &std::path::Path, turn: &Value) -> Result<Value> {
    let schema = &turn["params"]["outputSchema"];
    let prompt = turn["params"]["input"][0]["text"]
        .as_str()
        .context("Missing Inbox prompt")?;
    let messages: Vec<Value> = serde_json::from_str(prompt)?;
    ensure!(
        schema["required"] == json!(["text", "screen"])
            && schema["properties"]["screen"]["type"] == "null"
            && prompt.contains("Reviewed project update")
            && !prompt.contains("Outside the shared project")
            && !prompt.contains("local-thread-reference")
            && messages
                .last()
                .is_some_and(|m| m["user"] == true && m["text"] == "What needs review?"),
        "Unexpected data in the private Inbox question"
    );
    fs::File::create_new(root.join("inbox-answering"))?;
    let timeout = std::time::Instant::now() + std::time::Duration::from_secs(35);
    while !root.join("inbox-release").try_exists()? {
        ensure!(
            std::time::Instant::now() < timeout,
            "No Inbox reply release"
        );
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    Ok(json!({"text":"Review the project update.","screen":null}))
}

// Assert the exact visible preferences without writing any part of a
// question or its hints into the test logs.
fn check_preferences(turn: &Value) -> Result<Value> {
    let payload = turn["params"]["input"][0]["text"]
        .as_str()
        .context("Missing fixture input")?;
    let messages: Vec<Value> = serde_json::from_str(payload)?;
    let last = messages.last().context("Missing prompt")?;
    ensure!(last["user"] == true, "Expected a direct user question.");
    let text = last["text"].as_str().context("Missing text")?;
    let (hints, question) =
        if let Some((prefix, question)) = text.split_once("\n\nMy current request:\n") {
            let list = prefix
                .split_once('\n')
                .context("Missing advisory header")?
                .1;
            (serde_json::from_str::<Vec<String>>(list)?, question)
        } else {
            (Vec::new(), text)
        };
    // Synthetic exchanges prove which side assembled the transcript.
    // These questions may only receive the exact completed pairs below.
    let dialog = match question {
        "First mobile question" => Some((vec![], "Desktop answered the phone.")),
        "Followup mobile question" => Some((
            vec![("First mobile question", "Desktop answered the phone.")],
            "Desktop kept the context.",
        )),
        "First desktop question" => Some((vec![], "From the selected desktop.")),
        "Continue on phone" => Some((
            vec![("First desktop question", "From the selected desktop.")],
            "Shared context on the phone.",
        )),
        "Back on desktop" => Some((
            vec![
                ("First desktop question", "From the selected desktop."),
                ("Continue on phone", "Shared context on the phone."),
            ],
            "Shared context on the desktop.",
        )),
        "After revocation" => Some((vec![], "New private reply.")),
        _ => None,
    };
    if let Some((pairs, response)) = dialog {
        ensure!(
            messages.len() == pairs.len() * 2 + 1 && hints.is_empty(),
            "Incorrect desktop conversation length"
        );
        for (index, (user, assistant)) in pairs.iter().enumerate() {
            ensure!(
                messages[index * 2] == json!({"user":true,"text":user})
                    && messages[index * 2 + 1] == json!({"user":false,"text":assistant}),
                "Conversation was not reconstructed from the desktop"
            );
        }
        return Ok(json!({"text":response,"screen":null}));
    }
    let explicit = "Mention important blockers.";
    let habit = "Inferred only when consistent with explicit preferences. Use brief answers.";
    let expected = match question {
        "Shorter" | "More concise" | "Check preference" => vec![explicit],
        "Check style" => vec![explicit, habit],
        "Check pause"
        | "Brief report for first"
        | "Brief report for second"
        | "Use bullets"
        | "Use bullet points" => Vec::new(),
        "Brief report for third" => vec![
            "Inferred only when consistent with explicit preferences. Use bullet points for summaries.",
        ],
        _ => anyhow::bail!("Unexpected preference test question"),
    };
    ensure!(
        hints == expected,
        "Unexpected preferences applied to question"
    );
    Ok(json!({"text":"Preference test passed.","screen":null}))
}

// Validate the entire workspace envelope at the model boundary. Keep only
// the fixture's route and model labels in the test log, never the prompt.
fn workspace_reply(root: &std::path::Path, turn: &Value) -> Result<Value> {
    let schema = &turn["params"]["outputSchema"];
    let payload = turn["params"]["input"][0]["text"]
        .as_str()
        .context("Missing input")?;
    let messages: Vec<Value> = serde_json::from_str(payload)?;
    ensure!(
        schema["required"] == json!(["text", "screen"])
            && schema["properties"]["screen"]["type"] == "null"
            && messages.len() == 2
            && messages
                .iter()
                .all(|m| m["user"] == true
                    && m["text"].as_str().is_some_and(|s| !s.trim().is_empty())),
        "Workspace requests must use an isolated, tool-free question"
    );
    let data: Value = serde_json::from_str(messages[0]["text"].as_str().unwrap())?;
    let snapshot = data.as_object().context("Missing host snapshot")?;
    let view = &data["view"];
    let request = &messages[1]["text"];
    let activity = &data["activity"];
    let task = data["task"].as_str().context("Missing workspace task")?;
    ensure!(
        snapshot.len() == 5
            && data["now"].is_number()
            && (view == "desktop" || view == "paired project")
            && data["selected_model"].is_string()
            && (activity.is_null() || activity.is_object())
            && (!task.contains("private assistant preferences")
                || request == "Review my assistant preferences.")
            && !payload.contains("fixture-private-teaching")
            && !payload.contains("togle-reach-fixture-"),
        "Unexpected workspace context"
    );
    let text = if !activity.is_null() {
        ensure!(
            activity.as_object().is_some_and(|object| object
                .keys()
                .all(|k| matches!(k.as_str(), "working" | "waiting" | "idle" | "jobs")))
                && activity["working"].is_u64()
                && activity["waiting"].is_u64()
                && activity["idle"].is_u64()
                && (activity["jobs"].is_null()
                    || (activity["jobs"]
                        .as_object()
                        .is_some_and(|jobs| jobs.len() == 2)
                        && activity["jobs"]["enabled"].is_u64()
                        && (activity["jobs"]["next"].is_null()
                            || activity["jobs"]["next"].is_i64()))),
            "Only activity totals may reach the model"
        );
        format!(
            "AI report · {} working · {} waiting for you · {} idle",
            activity["working"], activity["waiting"], activity["idle"]
        )
    } else {
        "AI checked your request.".to_owned()
    };
    let mut log = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(root.join("workspace-requests.jsonl"))?;
    writeln!(
        log,
        "{}",
        json!({"view":view,"activity":activity,"model":data["selected_model"]})
    )?;
    if root.join("workspace-hold").is_file() {
        let timeout = std::time::Instant::now() + std::time::Duration::from_secs(40);
        while root.join("workspace-hold").is_file() {
            ensure!(
                std::time::Instant::now() < timeout,
                "Timed out waiting to release workspace reply"
            );
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }
    if root.join("workspace-fail").is_file() {
        return Ok(json!({"text":"","screen":null}));
    }
    Ok(json!({"text":text,"screen":null}))
}

fn service_reply(root: &std::path::Path) -> Result<()> {
    use std::io::Read;
    ensure!(
        env::current_dir()?
            .canonicalize()?
            .starts_with(root.canonicalize()?),
        "Service checks require a disposable project."
    );
    let mut prompt = String::new();
    std::io::stdin().take(16_384).read_to_string(&mut prompt)?;
    if prompt.starts_with("Prepare a concise agenda, decisions to make,")
        && prompt.contains("\nMeeting: Fixture planning\n")
    {
        use std::io::Write;
        let mut log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(root.join("private-preparation.jsonl"))?;
        let home = PathBuf::from(env::var_os("CODEX_HOME").context("No preparation home")?);
        let profile = home
            .file_name()
            .context("No preparation profile")?
            .to_string_lossy();
        writeln!(log, "{}", serde_json::to_string(&profile)?)?;
        println!("Private agenda prepared by CLI");
        return Ok(());
    }
    ensure!(
        prompt.starts_with("Use only read-only tools") && prompt.contains("Do not switch accounts"),
        "Expected a restricted check"
    );
    let request: Value = serde_json::from_str(prompt.lines().last().context("Missing request")?)?;
    ensure!(
        request["params"]["readOnly"] == true && request["jsonrpc"] == "2.0",
        "Unexpected check"
    );
    let service = request["params"]["service"]
        .as_str()
        .context("No service")?;
    let result = match service {
        "calendar" => json!({"calendarId":"test-calendar","events":[],"complete":true}),
        "github" => {
            ensure!(
                prompt.contains("GitHub review requests")
                    && prompt.contains("Never comment, approve, merge"),
                "Expected a read-only GitHub review"
            );
            json!({"tenantId":"fixture-account","items":[{"threadId":"repo-42-pr-7","title":"Tools #7 needs review","next":"Inspect the failed check"}]})
        }
        "email" | "slack" | "jira" => {
            json!({"items":[{"threadId":"fixture-001","tenantId":"fixture-team","title":"Grouped service update","next":"Review the project timeline"}]})
        }
        _ => anyhow::bail!("Unsupported service"),
    };
    let mut log = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(root.join("service-checks.jsonl"))?;
    writeln!(log, "{}", json!({"service":service}))?;
    let mut reply = json!({"jsonrpc":"2.0","id":request["id"],"result":result});
    if root.join("service-no-access").try_exists()? {
        reply = json!({"jsonrpc":"2.0","id":request["id"],"error":{"code":-32001,"message":"Unavailable"}});
    }
    println!("{reply}");
    Ok(())
}

// A disposable account reader owns one fresh socket directory in the
// runtime's temporary area. Reject arbitrary paths supplied as arguments.
fn private_reader_socket(path: &std::path::Path) -> bool {
    let Some(dir) = path.parent().and_then(std::path::Path::parent) else {
        return false;
    };
    let Some(root) = dir.parent() else {
        return false;
    };
    let Some(id) = dir
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("togle-"))
    else {
        return false;
    };
    #[cfg(unix)]
    let bases = [Some(env::temp_dir()), Some(PathBuf::from("/tmp"))];
    #[cfg(windows)]
    let bases = [
        env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Temp")),
        env::var_os("LOCALAPPDATA").map(PathBuf::from),
        env::var_os("USERPROFILE").map(PathBuf::from),
    ];
    id.len() == 12
        && id.bytes().all(|b| b.is_ascii_alphanumeric())
        && bases.into_iter().flatten().any(|base| base == root)
        && dir.symlink_metadata().is_ok_and(|m| m.is_dir())
        && dir.join(".t/s") == path
        && !dir.join(".t").exists()
}

fn main() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let home = PathBuf::from(env::var_os("CODEX_HOME").context("Fixture home is missing")?);
    let root = home
        .parent()
        .and_then(|p| p.parent())
        .context("No fixture root")?;
    ensure!(
        root.file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("togle-reach-fixture-"))
            && fs::read_to_string(root.join("allow-goal-fixture"))? == "local-only"
            && home.join("togle-profile.json").is_file(),
        "Use a disposable reach-live profile."
    );
    if args == ["exec", "--sandbox", "read-only", "--ephemeral", "-"] {
        return service_reply(root);
    }
    ensure!(
        args.len() == 3 && args[0] == "app-server" && args[1] == "--listen",
        "Unexpected fixture arguments"
    );
    let socket = match args[2].strip_prefix("unix://") {
        Some("") => home.join("app-server-control/app-server-control.sock"),
        Some(path) if std::path::Path::new(path) == home.join(".t/s") => PathBuf::from(path),
        Some(path)
            if home.join("allow-usage-fixture").is_file()
                && private_reader_socket(std::path::Path::new(path)) =>
        {
            PathBuf::from(path)
        }
        _ => anyhow::bail!("Unexpected fixture socket"),
    };
    fs::create_dir_all(socket.parent().context("Missing socket folder")?)?;
    let listener = UnixListener::bind(&socket)?;
    loop {
        let (stream, _) = listener.accept()?;
        let mut wire = accept(stream).map_err(|_| anyhow::anyhow!("Fixture handshake failed"))?;
        let init = request(&mut wire, "initialize")?;
        ensure!(
            init["params"]["clientInfo"]["name"] == "togle_native_geni",
            "Only Geni can call this fixture."
        );
        send(&mut wire, json!({"id":1,"result":{}}))?;
        request(&mut wire, "initialized")?;
        let read = request(&mut wire, "account/read")?;
        ensure!(
            read["params"] == json!({"refreshToken":false}),
            "Unexpected authentication change"
        );
        let account = json!({
            "account":{"type":"chatgpt","planType":"plus"},"requiresOpenaiAuth":true,
            "userId":"fixture","workspaceRouting":{"chatgptAccountId":"test-workspace"}
        });
        send(&mut wire, json!({"id":2,"result":account}))?;
        let start: Value = serde_json::from_str(&wire.read()?.into_text()?)?;
        if start["method"] == "account/rateLimits/read" {
            ensure!(
                home.join("allow-usage-fixture").is_file()
                    && start["id"] == 3
                    && start["params"] == json!({"excludeResetCreditDetails":true}),
                "Unexpected allowance request"
            );
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs();
            let allowed = !home.join("usage-blocked").is_file();
            send(
                &mut wire,
                json!({"id":3,"result":{
                    "accountId":"test-workspace","ordinaryUsageAllowed":allowed,
                    "rateLimits":{"limitId":"codex","planType":"plus","primary":{"usedPercent":31,"resetsAt":now+3600},
                        "secondary":{"usedPercent":47,"resetsAt":now+7200}}
                }}),
            )?;
            let again = request(&mut wire, "account/read")?;
            ensure!(
                again["id"] == 4 && again["params"] == json!({"refreshToken":false}),
                "Missing owner check"
            );
            writeln!(
                fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(home.join("usage-reads.txt"))?,
                "{allowed}"
            )?;
            send(&mut wire, json!({"id":4,"result":account}))?;
            continue;
        }
        if start["method"] == "model/list" {
            ensure!(
                start["params"] == json!({"limit":100,"cursor":null,"includeHidden":false}),
                "Model lookup must not include history or hidden choices"
            );
            send(
                &mut wire,
                json!({"id":3,"result":{"data":[
                {"model":"fixture-fast","id":"record-one","displayName":"Fast","inputModalities":["text"],"comment":"private"},
                {"model":"fixture-hidden","hidden":true},
                {"model":"fixture-audio","inputModalities":["audio"]},
                {"model":"fixture-fast","displayName":"Duplicate"}
            ],"nextCursor":"another"}}),
            )?;
            let second = request(&mut wire, "model/list")?;
            ensure!(
                second["params"]["cursor"] == "another"
                    && second["params"]["includeHidden"] == false,
                "Missing model cursor"
            );
            send(
                &mut wire,
                json!({"id":4,"result":{"data":[
                {"model":"fixture-plan","displayName":"Planning","hidden":false,"inputModalities":["text","image"]},
                {"model":"fixture-no-label","displayName":"sk-invalid-fixture-1234567890"},
                {"model":"fixture-fast","displayName":"Duplicate across pages"}
            ],"nextCursor":null}}),
            )?;
            continue;
        }
        ensure!(start["method"] == "thread/start", "Unexpected request");
        let params = &start["params"];
        ensure!(
            params["ephemeral"] == true
                && params["sandbox"] == "read-only"
                && params["approvalPolicy"] == "never"
                && params["dynamicTools"] == json!([])
                && params["environments"] == json!([])
                && params["isolatedDynamicTools"] == true,
            "Expected an isolated request"
        );
        let inbox = home.file_name().is_some_and(|name| name == "fixture-mail");
        if inbox {
            ensure!(
                params["developerInstructions"]
                    .as_str()
                    .is_some_and(|s| s.contains("a single reviewed connection")),
                "Expected a private Inbox question"
            );
        }
        let model = params.get("model").cloned().unwrap_or(json!("automatic"));
        let workspace = params["developerInstructions"]
            .as_str()
            .is_some_and(|s| s.contains("first message contains a host snapshot"));
        let mut choices = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(root.join(if workspace {
                "workspace-models.jsonl"
            } else {
                "goal-models.jsonl"
            }))?;
        writeln!(choices, "{model}")?;
        send(
            &mut wire,
            json!({"id":3,"result":{
                "model":model, "thread":{"id":"fixture","ephemeral":true},"sandbox":{"type":"readOnly","networkAccess":false},
                "isolatedDynamicTools":true,"approvalPolicy":"never"
            }}),
        )?;
        let turn = request(&mut wire, "turn/start")?;
        let answer = if workspace {
            workspace_reply(root, &turn)?
        } else if inbox {
            inbox_reply(root, &turn)?
        } else if turn["params"]["outputSchema"]["required"] == json!(["subjects"]) {
            let text = turn["params"]["input"][0]["text"]
                .as_str()
                .context("No task data")?;
            let messages: Vec<Value> = serde_json::from_str(text)?;
            ensure!(
                messages.len() == 1 && messages[0]["user"] == true,
                "Subject sorting included earlier chat"
            );
            let prompt: Value =
                serde_json::from_str(messages[0]["text"].as_str().context("Missing task data")?)?;
            let rows = prompt["tasks"].as_array().context("Missing task list")?;
            let subjects = rows
                .iter()
                .map(|row| {
                    let name = match row["name"].as_str() {
                        Some("Refund totals" | "Discount rounding") => "Billing",
                        _ => "Extra",
                    };
                    json!({"id": row["id"], "subject":name})
                })
                .collect::<Vec<_>>();
            let mut file = fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(root.join("subject-requests.jsonl"))?;
            writeln!(file, "{prompt}")?;
            json!({"subjects":subjects})
        } else if turn["params"]["outputSchema"]["required"] == json!(["text", "screen"]) {
            check_preferences(&turn)?
        } else {
            let schema = &turn["params"]["outputSchema"];
            ensure!(
                schema["required"] == json!(["summary", "drafts"])
                    && schema["properties"].get("screen").is_none(),
                "Expected a goal plan"
            );
            let prompt = turn["params"]["input"][0]["text"]
                .as_str()
                .context("Missing input")?;
            let messages: Vec<Value> = serde_json::from_str(prompt)?;
            ensure!(
                messages.len() == 1 && messages[0]["user"] == true,
                "Goal planning leaked previous history"
            );
            let mut log = fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(root.join("goal-requests.jsonl"))?;
            writeln!(
                log,
                "{}",
                messages[0]["text"].as_str().context("Expected JSON")?
            )?;
            json!({"summary":"Check the pricing layout.", "drafts":[
                {"source":1,"text":"Review the pricing page."},
                {"source":1,"text":"Do not duplicate a proposal."},
                {"source":99,"text":"Never target an unrelated agent."}
            ]})
        };
        send(
            &mut wire,
            json!({"id":4,"result":{"turn":{"id":"planned"}}}),
        )?;
        send(
            &mut wire,
            json!({"method":"item/completed","params":{
                "threadId":"fixture","turnId":"planned","item":{"type":"agentMessage","phase":"final_answer",
                "text":answer.to_string()}
            }}),
        )?;
        send(
            &mut wire,
            json!({"method":"turn/completed","params":{
                "threadId":"fixture","turn":{"id":"planned","status":"completed"}
            }}),
        )?;
    }
}
