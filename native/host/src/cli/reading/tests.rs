//! The exact limits on each command line. Nothing starts here, but for the one
//! test that runs by hand.
use super::*;
use std::fs;

const TOOLS: [&str; 2] = ["search_threads", "get_thread"];

fn after<'a>(line: &'a [String], start: &str) -> Vec<&'a str> {
    let line = line.iter().map(String::as_str);
    line.filter_map(|word| word.strip_prefix(start)).collect()
}

#[test]
fn the_terminal_of_an_account_agent_gets_no_tool_that_acts() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("config.toml");
    let settings = r#"
sandbox_mode = "danger-full-access"
approval_policy = "on-request"
[mcp_servers.gmail]
url = "https://mail.example.org/mcp"
[mcp_servers.other]
command = "server"
enabled_tools = ["send_message"]
"#;
    fs::write(&file, settings).unwrap();
    let line = view([file].into_iter()).unwrap();
    let start = ["--sandbox", "read-only", "--disable", "shell_tool", "-c"];
    assert_eq!(line[..start.len()], start);
    let end = [
        "--ask-for-approval",
        "never",
        "-c",
        "check_for_update_on_startup=false",
    ];
    assert_eq!(line[line.len() - end.len()..], end);
    // Not even the tools that only read, which a check gets.
    assert_eq!(
        after(&line, "mcp_servers."),
        ["gmail.enabled=false", "other.enabled=false"]
    );
    for feature in ["apps", "plugins", "hooks", "unified_exec", "multi_agent"] {
        assert_eq!(after(&line, &format!("features.{feature}=")), ["false"]);
    }
    for word in ["--ephemeral", "--skip-git-repo-check", "--ignore-rules"] {
        assert!(!line.iter().any(|part| part == word), "{word}");
    }
}

#[test]
fn a_read_through_an_app_starts_without_anything_else_that_acts() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("config.toml");
    let settings = r#"
profile = "work"
sandbox_mode = "danger-full-access"
[features]
apps = true
plugins = true
[mcp_servers.other]
command = "server"
"#;
    fs::write(&file, settings).unwrap();
    let view = server([file.clone()].into_iter(), true).unwrap();
    // An account terminal has no apps, in any part of the settings.
    assert_eq!(after(&view, "features.apps="), ["false"]);
    assert_eq!(after(&view, "profiles.work.features.apps="), ["false"]);
    let line = server([file].into_iter(), false).unwrap();
    assert_eq!(line[..2], ["--disable", "shell_tool"]);
    assert!(line[2..].chunks(2).all(|pair| pair[0] == "-c"));
    // Whether apps are on stays as the person has it.
    assert!(after(&line, "features.apps=").is_empty());
    assert!(after(&line, "profiles.work.features.apps=").is_empty());
    for feature in ["plugins", "hooks", "unified_exec", "shell_snapshot"] {
        assert_eq!(after(&line, &format!("features.{feature}=")), ["false"]);
    }
    assert_eq!(
        after(&line, "profiles.work.features.shell_tool="),
        ["false"]
    );
    assert_eq!(after(&line, "mcp_servers."), ["other.enabled=false"]);
    assert_eq!(after(&line, "sandbox_mode="), [r#""read-only""#]);
    assert_eq!(after(&line, "approval_policy="), [r#""never""#]);
}

/// Run this after a Codex update, with `TOGLE_REAL_CODEX` naming its program:
/// an account terminal has to open with it. The home holds only made-up
/// settings, and nothing signs in or asks a model.
#[test]
#[ignore = "needs an installed Codex"]
fn the_installed_codex_holds_an_account_terminal() {
    let program = std::env::var_os("TOGLE_REAL_CODEX").expect("TOGLE_REAL_CODEX");
    let home = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let settings = r#"
sandbox_mode = "danger-full-access"
approval_policy = "on-request"
web_search = "live"
[features]
apps = true
plugins = true
[mcp_servers.madeup]
command = "made-up-server"
[apps.madeup_app]
enabled = true
"#;
    fs::write(home.path().join("config.toml"), settings).unwrap();
    let view = apps::View {
        program: program.into(),
        settings: view_settings(home.path()).unwrap(),
        home: home.path().to_owned(),
        folder: folder.path().to_owned(),
    };
    assert_eq!(view.held(), Ok(()));
}

#[test]
fn codex_gets_the_listed_tools_of_its_servers_and_nothing_else() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("config.toml");
    let settings = r#"
sandbox_mode = "danger-full-access"
approval_policy = "on-request"
[mcp_servers.gmail]
url = "https://mail.example.org/mcp"
[mcp_servers.narrow]
command = "server"
enabled_tools = ["get_thread", "send_message"]
[mcp_servers.other]
command = "server"
enabled_tools = ["send_message"]
"#;
    fs::write(&file, settings).unwrap();
    let line = codex([file.clone()].into_iter(), &TOOLS).unwrap();
    let start = [
        "--sandbox",
        "read-only",
        "--ephemeral",
        "--skip-git-repo-check",
        "--ignore-rules",
        "--disable",
        "shell_tool",
        "-c",
        "notify=[]",
        "-c",
        "agents.enabled=false",
        "-c",
        r#"approval_policy="never""#,
        "-c",
        r#"web_search="disabled""#,
        "-c",
        "features.unified_exec=false",
    ];
    assert_eq!(line[..start.len()], start);
    for feature in ["hooks", "plugins", "apps", "multi_agent", "browser_use"] {
        assert_eq!(after(&line, &format!("features.{feature}=")), ["false"]);
    }
    // What the person took away stays away.
    assert_eq!(
        after(&line, "mcp_servers."),
        [
            r#"gmail.enabled_tools=["search_threads","get_thread"]"#,
            r#"narrow.enabled_tools=["get_thread"]"#,
            "other.enabled=false",
        ]
    );
    // Each setting stands behind its switch.
    let settings = line.iter().skip(7).collect::<Vec<_>>();
    assert!(
        settings
            .chunks(2)
            .all(|pair| pair[0] == "-c" && pair[1].contains('='))
    );

    // Without a list every server goes.
    let line = codex([file.clone()].into_iter(), &[]).unwrap();
    let servers = ["gmail", "narrow", "other"].map(|name| format!("{name}.enabled=false"));
    assert_eq!(after(&line, "mcp_servers."), servers);

    // Nothing starts with settings that Togle can’t read or name.
    for broken in [
        "[mcp_servers",
        "mcp_servers = 4",
        "[mcp_servers.\"a.b\"]\ncommand = \"server\"",
        "[mcp_servers.a]\nenabled_tools = \"all\"",
        "[mcp_servers.a]\nenabled_tools = [1]",
        "profile = 4",
        "profile = \"a.b\"",
    ] {
        fs::write(&file, broken).unwrap();
        let line = codex([file.clone()].into_iter(), &TOOLS);
        assert_eq!(line.unwrap_err().to_string(), UNREADABLE, "{broken}");
    }
    let nowhere = home.path().join("missing.toml");
    let line = codex([nowhere].into_iter(), &TOOLS).unwrap();
    assert!(after(&line, "mcp_servers.").is_empty());
}

/// The settings can choose a named part of themselves, which outranks the rest.
#[test]
fn a_named_part_of_the_codex_settings_gets_the_same_limits() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("config.toml");
    let settings = r#"
profile = "work"
[profiles.work]
approval_policy = "on-request"
web_search = "live"
[profiles.work.features]
shell_tool = true
unified_exec = true
[profiles.idle.features]
shell_tool = true
"#;
    fs::write(&file, settings).unwrap();
    let line = codex([file].into_iter(), &TOOLS).unwrap();
    let work = after(&line, "profiles.work.");
    let start = [
        r#"approval_policy="never""#,
        r#"web_search="disabled""#,
        "features.shell_tool=false",
        "features.unified_exec=false",
    ];
    assert_eq!(work[..start.len()], start);
    // The part has everything that the rest of the settings has.
    let rest = after(&line, "features.");
    let part: Vec<_> = work
        .iter()
        .filter_map(|word| word.strip_prefix("features."))
        .filter(|word| *word != "shell_tool=false")
        .collect();
    assert_eq!(part, rest);
    // Nobody chose the other one.
    assert!(after(&line, "profiles.idle").is_empty());
}

#[test]
fn claude_gets_the_listed_tools_of_its_servers_and_nothing_else() {
    let parent = tempfile::tempdir().unwrap();
    let home = parent.path().join(".claude");
    fs::create_dir(&home).unwrap();
    let folder = Path::new(if cfg!(windows) {
        r"D:\Work\App"
    } else {
        "/work/app"
    });
    let here = folder.to_string_lossy().replace('\\', "/");
    let settings = serde_json::json!({
        "mcpServers": {"my.mail": {"command": "server"}},
        "projects": {
            here: {"mcpServers": {"local": {"command": "server"}}},
            "/elsewhere": {"mcpServers": {"foreign": {"command": "server"}}},
        },
    });
    // The ordinary account keeps its servers beside the folder.
    fs::write(parent.path().join(".claude.json"), settings.to_string()).unwrap();
    let line = claude(&home, folder, &TOOLS).unwrap();
    let start = [
        "--restricted",
        "--tools",
        "",
        "--permission-mode",
        "dontAsk",
        "--no-chrome",
        "--disable-slash-commands",
    ];
    assert_eq!(line[..start.len()], start);
    assert_eq!(line.len(), start.len() + 1);
    let rules = after(&line, "--allowedTools=")[0];
    let rules: BTreeSet<_> = rules.split(',').collect();
    for server in ["my_mail", "local", "claude_ai_Gmail"] {
        for tool in TOOLS {
            assert!(rules.contains(format!("mcp__{server}__{tool}").as_str()));
        }
    }
    assert_eq!(rules.len(), 2 * (2 + CONNECTORS.len()));
    // No rule stands for a whole server.
    let whole = |rule: &&str| !TOOLS.iter().any(|tool| rule.ends_with(tool));
    assert!(!rules.iter().any(whole));

    let line = claude(&home, folder, &[]).unwrap();
    let rest = ["--strict-mcp-config", "--disallowedTools=mcp__*"];
    assert_eq!(line[start.len()..], rest);

    fs::write(home.join(".claude.json"), "{").unwrap();
    let line = claude(&home, folder, &TOOLS);
    assert_eq!(line.unwrap_err().to_string(), UNREADABLE);
}

#[test]
fn hermes_keeps_its_servers_and_loses_its_own_tools() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("config.yaml");
    let line = |tools: &[&str]| hermes(&file, tools).map(|line| line.join(" "));
    assert_eq!(line(&TOOLS).unwrap(), "--toolsets todo");
    let settings = "model:\n  default: made-up\nmcp_servers:\n  # Mail\n  gmail:\n    command: server\n    args:\n    - one: two\n  \"work-mail\":\n    url: https://mail.example.org\ntoolsets:\n- all\n";
    fs::write(&file, settings).unwrap();
    assert_eq!(
        line(&TOOLS).unwrap(),
        "--toolsets todo,mcp-gmail,mcp-work-mail"
    );
    assert_eq!(line(&[]).unwrap(), "--toolsets todo");
    fs::write(&file, "mcp_servers: {}\n").unwrap();
    assert_eq!(line(&TOOLS).unwrap(), "--toolsets todo");
    for broken in [
        "mcp_servers: {a: {command: b}}\n",
        "mcp_servers:\n  a,all:\n    command: b\n",
        "mcp_servers:\n  - a\n",
        "mcp_servers:\n    a:\n      command: b\n  c:\n    command: d\n",
    ] {
        fs::write(&file, broken).unwrap();
        assert_eq!(
            line(&TOOLS).unwrap_err().to_string(),
            UNREADABLE,
            "{broken}"
        );
    }
}

#[test]
fn an_agent_without_one_of_the_limits_is_too_old() {
    for words in [
        "error: unknown option '--restricted'",
        "error: unexpected argument '--ignore-rules' found",
        "Error: Unknown feature flag: shell_tool",
        "hermes: error: unrecognized arguments: --toolsets",
    ] {
        assert!(too_old(words), "{words}");
    }
    assert!(!too_old("Please sign in again"));
}

#[cfg(feature = "geni-api")]
#[test]
fn a_profile_with_a_github_server_is_known_by_name_or_address() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("config.toml");
    let has = |settings: &str| {
        fs::write(&file, settings).unwrap();
        has_server(home.path(), "github")
    };
    assert!(has("[mcp_servers.GitHub]\nurl = \"https://example.org\"\n"));
    assert!(has(
        "[mcp_servers.code]\nurl = \"https://api.githubcopilot.com/mcp/\"\n"
    ));
    assert!(has(
        "[mcp_servers.code]\ncommand = \"docker\"\nargs = [\"run\", \"ghcr.io/github/github-mcp-server\"]\n"
    ));
    assert!(!has(
        "[mcp_servers.github]\ncommand = \"a\"\nenabled = false\n"
    ));
    assert!(!has("[mcp_servers.gmail]\ncommand = \"a\"\n"));
    assert!(!has(""));
}

/// Only the file of this test counts, whatever this computer has.
fn unlisted_with(settings: &str, service: Service) -> Option<String> {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("config.toml");
    fs::write(&file, settings).unwrap();
    unlisted_in([file].into_iter(), service, &[])
}

#[test]
fn a_check_keeps_a_server_that_may_hold_what_it_reads() {
    let through = |settings: &str, service, noted: &[&str]| {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("config.toml");
        fs::write(&file, settings).unwrap();
        let noted: Vec<_> = noted.iter().map(|&name| name.to_owned()).collect();
        through_server_in([file].into_iter(), service, &noted)
    };
    for server in [
        "[mcp_servers.imap]\ncommand = \"a\"\n",
        "[mcp_servers.post]\ncommand = \"npx\"\nargs = [\"-y\", \"some-smtp-mcp\"]\n",
        "[mcp_servers.post]\ncommand = 'C:\\bin\\uvx.exe'\nargs = [\"--from\", \"jmap-mcp\"]\n",
    ] {
        assert!(through(server, Service::Email, &[]), "{server}");
    }
    for server in [
        "[mcp_servers.caldav]\ncommand = \"a\"\n",
        "[mcp_servers.dates]\nurl = \"https://caldav.example.org\"\n",
    ] {
        assert!(through(server, Service::Calendar, &[]), "{server}");
    }
    // What a program works on says nothing about it.
    for server in [
        "[mcp_servers.files]\ncommand = \"npx\"\nargs = [\"server-filesystem\", 'C:\\a\\workspace']\n",
        "[mcp_servers.files]\ncommand = \"node\"\nargs = [\"/srv/mail/index.js\"]\n",
        "[mcp_servers.files]\ncommand = \"files\"\nargs = [\"workspace\"]\n",
    ] {
        assert!(!through(server, Service::Email, &[]), "{server}");
    }
    // A note counts while its server is on.
    let bridge = "[mcp_servers.bridge]\ncommand = \"a\"\n";
    assert!(through(bridge, Service::Email, &["bridge"]));
    assert!(!through(bridge, Service::Email, &["gone"]));
    let off = format!("{bridge}enabled = false\n");
    assert!(!through(&off, Service::Email, &["bridge"]));
}

#[test]
fn a_codex_profile_without_a_known_mail_server_is_told_as_that() {
    let other = "[mcp_servers.node_repl]\ncommand = 'C:\\Microsoft\\365\\mail\\node_repl.exe'\n";
    let said = unlisted_with(other, Service::Email).unwrap();
    let mail = "Togle couldn’t identify an MCP server for mail in this profile’s Codex settings.";
    assert!(said.starts_with(mail), "{said}");
    // Checks read Codex apps, so the words don't say that they are left off.
    assert!(
        said.ends_with("or add a mail server to the profile, then check again."),
        "{said}"
    );
    // A server with a name like this may or may not read mail, so the words
    // claim nothing about what it has.
    let bridge = "[mcp_servers.bridge]\ncommand = \"a\"\n";
    let said = unlisted_with(bridge, Service::Email).unwrap();
    assert!(said.starts_with(mail), "{said}");
    assert!(
        !said.contains("list no") && !said.contains("nothing to"),
        "{said}"
    );
    let said = unlisted_with(bridge, Service::Calendar).unwrap();
    let calendars =
        "Togle couldn’t identify an MCP server for calendars in this profile’s Codex settings.";
    assert!(said.starts_with(calendars), "{said}");
    let off = "[mcp_servers.gmail]\ncommand = \"a\"\nenabled = false\n";
    assert!(unlisted_with(off, Service::Email).is_some(), "it is off");

    // A server that may hold the mailbox leaves the words about the sign-in.
    for server in [
        "[mcp_servers.gmail]\ncommand = \"a\"\n",
        "[mcp_servers.google]\nurl = \"https://workspace.example.org/mcp\"\n",
        "[mcp_servers.office]\ncommand = \"npx\"\nargs = [\"ms-365-mcp-server\"]\n",
        "[mcp_servers.tools]\ncommand = \"/opt/outlook-mcp\"\n",
        "[mcp_servers.hub]\nurl = \"https://mcp.composio.example\"\n",
    ] {
        assert_eq!(unlisted_with(server, Service::Email), None, "{server}");
    }
    let calendar = "[mcp_servers.gcal]\ncommand = \"a\"\n";
    assert_eq!(unlisted_with(calendar, Service::Calendar), None);
    assert!(unlisted_with(calendar, Service::Email).is_some());
    // Nothing is known about another service, or behind unreadable settings.
    assert_eq!(unlisted_with("", Service::Slack), None);
    assert_eq!(unlisted_with("[mcp_servers", Service::Email), None);
}

#[test]
fn grok_gets_only_listed_mcp_tools_and_fails_closed() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("config.toml");
    let settings = r#"
[mcp_servers.gmail]
command = "a"
[mcp_servers.narrow]
command = "b"
enabled_tools = ["get_thread", "send_message"]
[mcp_servers.off]
command = "c"
enabled = false
[mcp_servers.other]
command = "d"
enabled_tools = ["send_message"]
"#;
    fs::write(&file, settings).unwrap();
    let line = grok(&file, &TOOLS).unwrap();
    assert_eq!(
        &line[..7],
        [
            "--permission-mode",
            "dontAsk",
            "--tools",
            "",
            "--disable-web-search",
            "--no-subagents",
            "--no-memory",
        ]
    );
    assert_eq!(
        line[7],
        "--allowedTools=mcp__gmail__search_threads,mcp__gmail__get_thread,mcp__narrow__get_thread"
    );
    assert_eq!(
        grok(&file, &[]).unwrap().last().map(String::as_str),
        Some("--disallowedTools=mcp__*")
    );
    let nowhere = home.path().join("missing.toml");
    assert_eq!(
        grok(&nowhere, &TOOLS).unwrap().last().map(String::as_str),
        Some("--disallowedTools=mcp__*")
    );
    for broken in [
        "[mcp_servers",
        "mcp_servers = 4",
        "[mcp_servers.\"a.b\"]\ncommand = \"a\"",
        "[mcp_servers.a]\nenabled_tools = \"all\"",
        "[mcp_servers.a]\nenabled_tools = [1]",
    ] {
        fs::write(&file, broken).unwrap();
        assert_eq!(
            grok(&file, &TOOLS).unwrap_err().to_string(),
            UNREADABLE,
            "{broken}"
        );
    }
    let reading_dir = folder(Provider::Grok, home.path()).unwrap();
    assert!(reading_dir.ends_with("reading"));
}
