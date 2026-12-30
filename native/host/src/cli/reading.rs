//! Holds an agent to reading while nobody watches it. Text from outside can
//! ask for anything, so the command line takes away what a check never needs,
//! whatever the settings of the profile allow. When the settings can’t be
//! read, nothing starts.
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};
use togle_session::{Provider, Service};

pub(crate) mod apps;
pub(crate) mod links;

/// What an agent may do in a run that nobody watches.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Rights {
    /// What the profile allows. The person wrote the task.
    Profile,
    /// Only these tools of its MCP connections.
    Reading(&'static [&'static str]),
}

const UNREADABLE: &str =
    "Togle can’t read the settings of this profile, so it can’t limit the check to reading.";
/// More servers than a person connects. The command line stays short enough.
const SERVERS: usize = 40;
const SETTINGS: u64 = 32 * 1024 * 1024;
/// What a Codex that only looks has turned off.
const FEATURES: [&str; 19] = [
    "unified_exec",
    "code_mode",
    "js_repl",
    "hooks",
    "plugins",
    "apps",
    "multi_agent",
    "multi_agent_v2",
    "browser_use",
    "in_app_browser",
    "computer_use",
    "image_generation",
    "view_image",
    "memories",
    "goals",
    "tool_suggest",
    "skill_mcp_dependency_install",
    "request_permissions_tool",
    "exec_permission_approvals",
];

/// The part of the command line that limits this agent. It stands between the
/// command and the place for the prompt.
pub(super) fn arguments(
    provider: Provider,
    home: &Path,
    folder: &Path,
    tools: &[&str],
) -> Result<Vec<String>> {
    match provider {
        Provider::Codex => {
            let files = [Some(home.join("config.toml")), codex_of_computer()];
            codex(files.into_iter().flatten(), tools)
        }
        Provider::Claude => claude(home, folder, tools),
        Provider::Hermes => hermes(&home.join("config.yaml"), tools),
        Provider::Grok => grok(&home.join("config.toml"), tools),
        Provider::Antigravity => {
            anyhow::bail!("Choose an agent that supports background checks")
        }
    }
}

/// The options that hold the Codex terminal of an account agent to looking.
/// They go with `codex` and with `codex resume <id>` in the folder of
/// [`folder`]. The model gets no shell, no app and no MCP server, and nothing
/// can be approved, so the terminal can show and discuss what the checks said
/// and can change nothing with it.
pub(crate) fn view_arguments(home: &Path) -> Result<Vec<String>> {
    let files = [Some(home.join("config.toml")), codex_of_computer()];
    view(files.into_iter().flatten())
}

fn view(files: impl Iterator<Item = PathBuf>) -> Result<Vec<String>> {
    let mut line = codex(files, &[])?;
    // These belong to `codex exec`, and the terminal keeps its conversation.
    line.retain(|part| {
        !matches!(
            part.as_str(),
            "--ephemeral" | "--skip-git-repo-check" | "--ignore-rules"
        )
    });
    // The offer to update would install software from this terminal.
    let more = [
        "--ask-for-approval",
        "never",
        "-c",
        "check_for_update_on_startup=false",
    ];
    line.extend(more.map(str::to_owned));
    Ok(line)
}

/// The settings of the `codex app-server` with which a check reads through an
/// app. Apps stay as the person set them up. The shell, plugins, hooks and
/// every MCP server of the settings are off.
pub(crate) fn server_arguments(home: &Path) -> Result<Vec<String>> {
    let files = [Some(home.join("config.toml")), codex_of_computer()];
    server(files.into_iter().flatten(), false)
}

/// The limits of [`view_arguments`] as `codex app-server` takes them, to ask
/// Codex which of them hold.
pub(crate) fn view_settings(home: &Path) -> Result<Vec<String>> {
    let files = [Some(home.join("config.toml")), codex_of_computer()];
    server(files.into_iter().flatten(), true)
}

fn server(files: impl Iterator<Item = PathBuf>, no_apps: bool) -> Result<Vec<String>> {
    let mut line: Vec<String> = ["--disable", "shell_tool"].map(str::to_owned).into();
    let mut words = codex(files, &[])?.into_iter();
    while let Some(word) = words.next() {
        if word != "-c" {
            continue;
        }
        let setting = words.next().context(UNREADABLE)?;
        if no_apps || !setting.ends_with("features.apps=false") {
            line.extend([word, setting]);
        }
    }
    for setting in [
        r#"sandbox_mode="read-only""#,
        "features.shell_snapshot=false",
    ] {
        line.extend(["-c".to_owned(), setting.to_owned()]);
    }
    Ok(line)
}

/// Codex and Grok take more settings from the project, and those can start
/// programs. They need nothing of the project to read a service.
pub(crate) fn folder(provider: Provider, project: &Path) -> Result<PathBuf> {
    if !matches!(provider, Provider::Codex | Provider::Grok) {
        return Ok(project.to_owned());
    }
    let empty = crate::codex::dev_home()?.join("reading");
    std::fs::create_dir_all(&empty)?;
    Ok(empty)
}

/// Whether the agent refused to start because it doesn’t know one of the
/// limits.
pub(super) fn too_old(complaint: &str) -> bool {
    let complaint = complaint.to_ascii_lowercase();
    [
        "unknown option",
        "unexpected argument",
        "unknown feature flag",
        "unrecognized arguments",
    ]
    .iter()
    .any(|words| complaint.contains(words))
}

fn text(file: &Path) -> Result<Option<String>> {
    let file = match File::open(file) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => bail!(UNREADABLE),
    };
    let mut text = String::new();
    file.take(SETTINGS + 1)
        .read_to_string(&mut text)
        .context(UNREADABLE)?;
    ensure!(text.len() as u64 <= SETTINGS, UNREADABLE);
    Ok(Some(text))
}

/// The settings that count for every profile of this computer.
fn codex_of_computer() -> Option<PathBuf> {
    #[cfg(windows)]
    let folder = PathBuf::from(std::env::var_os("ProgramData")?).join(r"OpenAI\Codex");
    #[cfg(unix)]
    let folder = PathBuf::from("/etc/codex");
    Some(folder.join("config.toml"))
}

fn codex(files: impl Iterator<Item = PathBuf>, tools: &[&str]) -> Result<Vec<String>> {
    // Each server with the tools that the person already limits it to.
    let mut servers = BTreeMap::<String, Option<BTreeSet<String>>>::new();
    // A named part of the settings outranks the rest of them, also what stands
    // on the command line, so it gets the same limits.
    let mut parts = BTreeSet::from([String::new()]);
    for file in files {
        let Some(text) = text(&file)? else {
            continue;
        };
        let settings: toml_edit::DocumentMut = text.parse().ok().context(UNREADABLE)?;
        if let Some(name) = settings.get("profile") {
            let name = name.as_str().filter(|name| plain(name));
            parts.insert(format!("profiles.{}.", name.context(UNREADABLE)?));
        }
        let Some(listed) = settings.get("mcp_servers") else {
            continue;
        };
        for (name, server) in listed.as_table_like().context(UNREADABLE)?.iter() {
            let own = match server.get("enabled_tools") {
                None => None,
                Some(tools) => {
                    let tools = tools.as_array().context(UNREADABLE)?.iter();
                    let tools = tools.map(|tool| tool.as_str().map(str::to_owned));
                    Some(tools.collect::<Option<BTreeSet<_>>>().context(UNREADABLE)?)
                }
            };
            let kept = servers.entry(name.to_owned()).or_default();
            *kept = match (kept.take(), own) {
                (Some(one), Some(other)) => Some(one.intersection(&other).cloned().collect()),
                (one, other) => one.or(other),
            };
        }
    }
    ensure!(servers.len() <= SERVERS, UNREADABLE);
    let mut line: Vec<String> = [
        "--sandbox",
        "read-only",
        "--ephemeral",
        "--skip-git-repo-check",
        "--ignore-rules",
        // A version without this name has another way to run commands, so it
        // must not start.
        "--disable",
        "shell_tool",
    ]
    .map(str::to_owned)
    .into();
    let mut set = |setting: String| line.extend(["-c".to_owned(), setting]);
    set("notify=[]".into());
    set("agents.enabled=false".into());
    // Codex refuses a `-c` name that it doesn’t know, so each of these has to
    // be one of its names.
    for part in &parts {
        set(format!(r#"{part}approval_policy="never""#));
        set(format!(r#"{part}web_search="disabled""#));
        // The switch above names the shell for the rest of the settings.
        if !part.is_empty() {
            set(format!("{part}features.shell_tool=false"));
        }
        for feature in FEATURES {
            set(format!("{part}features.{feature}=false"));
        }
    }
    for (name, own) in servers {
        // Codex accepts no other names, and one with a dot would leave the
        // server without a limit.
        ensure!(plain(&name), UNREADABLE);
        let allowed: Vec<_> = tools
            .iter()
            .filter(|tool| own.as_ref().is_none_or(|own| own.contains(**tool)))
            .collect();
        if allowed.is_empty() {
            set(format!("mcp_servers.{name}.enabled=false"));
        } else {
            let allowed = serde_json::to_string(&allowed)?;
            set(format!("mcp_servers.{name}.enabled_tools={allowed}"));
        }
    }
    Ok(line)
}

/// Whether a Codex profile has an MCP server for this, by its name or its
/// address. Unreadable settings count as none, because the check itself says
/// what is wrong with them.
pub(crate) fn has_server(home: &Path, word: &str) -> bool {
    let files = [Some(home.join("config.toml")), codex_of_computer()];
    files.into_iter().flatten().any(|file| {
        let settings = text(&file).ok().flatten();
        let settings = settings.and_then(|text| text.parse::<toml_edit::DocumentMut>().ok());
        settings.is_some_and(|settings| {
            servers_on(&settings).any(|server| {
                let place = [Some(server.name), server.url, server.program];
                let mut said = place.into_iter().flatten().chain(server.args);
                said.any(|text| text.to_ascii_lowercase().contains(word))
            })
        })
    })
}

/// Whether a check of this service goes through a server of its Codex profile.
/// That is one that is on and that a verified check called before, or whose
/// name, address or program names the service. Settings that Togle can't read
/// count as one, because the usual check says what is wrong with them.
pub(crate) fn through_server(home: &Path, service: Service, noted: &[String]) -> bool {
    let files = [Some(home.join("config.toml")), codex_of_computer()];
    through_server_in(files.into_iter().flatten(), service, noted)
}

fn through_server_in(
    files: impl Iterator<Item = PathBuf>,
    service: Service,
    noted: &[String],
) -> bool {
    for file in files {
        let text = match text(&file) {
            Ok(Some(text)) => text,
            Ok(None) => continue,
            Err(_) => return true,
        };
        let Ok(settings) = text.parse::<toml_edit::DocumentMut>() else {
            return true;
        };
        let held = servers_on(&settings)
            .any(|server| noted.iter().any(|name| name == server.name) || server.holds(service));
        if held {
            return true;
        }
    }
    false
}

/// What the settings say about one MCP server.
struct Server<'a> {
    name: &'a str,
    url: Option<&'a str>,
    program: Option<&'a str>,
    args: Vec<&'a str>,
}

impl<'a> Server<'a> {
    /// Whether its name, address or program says that it may hold what a check
    /// of this service reads. Togle can't see the tools of a server without
    /// starting it, so it goes by these words.
    fn holds(&self, service: Service) -> bool {
        let words: &[&str] = match service {
            Service::Email => &["mail", "imap", "smtp", "jmap", "pop3", "thunderbird"],
            Service::Calendar => &["calendar", "gcal", "caldav", "calendly"],
            _ => return false,
        };
        // Each of these can hold both.
        const SUITES: [&str; 9] = [
            "outlook",
            "workspace",
            "gsuite",
            "365",
            "composio",
            "zapier",
            "icloud",
            "nylas",
            "zimbra",
        ];
        let places = [Some(self.name), self.url].into_iter().flatten();
        places.chain(self.programs()).any(|text| {
            let text = text.to_ascii_lowercase();
            words.iter().chain(&SUITES).any(|word| text.contains(word))
        })
    }

    /// The program that runs. A launcher runs what its words name, which can be
    /// a package or an address. The folders and files that a program works on
    /// say nothing about it.
    fn programs(&self) -> impl Iterator<Item = &'a str> {
        const LAUNCHERS: [&str; 15] = [
            "bun", "bunx", "cmd", "deno", "docker", "node", "npm", "npx", "pipx", "pnpm", "podman",
            "python", "python3", "uv", "uvx",
        ];
        let file = self
            .program
            .and_then(|path| path.rsplit(['/', '\\']).next());
        let launcher = file.is_some_and(|file| {
            let stem = file.split('.').next().unwrap_or(file).to_ascii_lowercase();
            LAUNCHERS.contains(&stem.as_str())
        });
        let words = if launcher {
            self.args.clone()
        } else {
            Vec::new()
        };
        let named = words.into_iter().filter(|word| {
            let path = word.starts_with(['/', '.', '~']) || word.get(1..2) == Some(":");
            !path && !word.starts_with('-') && !word.contains(['\\', '='])
        });
        file.into_iter().chain(named)
    }
}

/// The MCP servers of these Codex settings that are on.
fn servers_on(settings: &toml_edit::DocumentMut) -> impl Iterator<Item = Server<'_>> {
    let servers = settings.get("mcp_servers");
    let servers = servers.and_then(toml_edit::Item::as_table_like);
    let servers = servers.into_iter().flat_map(|servers| servers.iter());
    servers.filter_map(|(name, server)| {
        let on = server.get("enabled").and_then(toml_edit::Item::as_bool) != Some(false);
        let word = |key| server.get(key).and_then(|value| value.as_str());
        let args = server.get("args").and_then(toml_edit::Item::as_array);
        let args = args.into_iter().flatten().filter_map(|arg| arg.as_str());
        on.then(|| Server {
            name,
            url: word("url"),
            program: word("command"),
            args: args.collect(),
        })
    })
}

/// How the words of [`unlisted`] begin. The window reads them by this.
const NO_SERVER: &str = "Togle couldn’t identify an MCP server for ";

/// What to say about a Codex check that reached no tool, when Togle can't
/// identify an MCP server for the service in the settings of its profile.
/// Nothing for another service, and when the check had a server to go through,
/// see [`through_server`].
pub(crate) fn unlisted(home: &Path, service: Service, noted: &[String]) -> Option<String> {
    let files = [Some(home.join("config.toml")), codex_of_computer()];
    unlisted_in(files.into_iter().flatten(), service, noted)
}

fn unlisted_in(
    files: impl Iterator<Item = PathBuf>,
    service: Service,
    noted: &[String],
) -> Option<String> {
    // A server with another name can still have the tools, which is why the
    // notice says no more than what Togle could identify.
    let (what, app, kind) = match service {
        Service::Email => ("mail", "Gmail", "mail"),
        Service::Calendar => ("calendars", "Google Calendar", "calendar"),
        _ => return None,
    };
    if through_server_in(files, service, noted) {
        return None;
    }
    Some(format!(
        "{NO_SERVER}{what} in this profile’s Codex settings. Connect {app} with /apps in a Codex terminal or add a {kind} server to the profile, then check again."
    ))
}

fn plain(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// Connections of a Claude account. Claude Code gets them from the account
/// and not from a file.
const CONNECTORS: [&str; 8] = [
    "claude_ai_Gmail",
    "claude_ai_Google_Calendar",
    "claude_ai_Microsoft_365",
    "claude_ai_Slack",
    "claude_ai_Atlassian",
    "claude_ai_Atlassian_Rovo",
    "claude_ai_GitHub",
    "claude_ai_github",
];

fn claude(home: &Path, folder: &Path, tools: &[&str]) -> Result<Vec<String>> {
    let mut line: Vec<String> = [
        "--restricted",
        "--tools",
        "",
        "--permission-mode",
        "dontAsk",
        "--no-chrome",
        "--disable-slash-commands",
    ]
    .map(str::to_owned)
    .into();
    if tools.is_empty() {
        line.push("--strict-mcp-config".into());
        line.push("--disallowedTools=mcp__*".into());
        return Ok(line);
    }
    let mut servers: BTreeSet<String> = CONNECTORS.map(str::to_owned).into();
    // The ordinary account keeps the file beside its folder.
    let beside = home
        .file_name()
        .is_some_and(|name| name == ".claude")
        .then(|| home.with_file_name(".claude.json"));
    for file in [Some(home.join(".claude.json")), beside]
        .into_iter()
        .flatten()
    {
        let Some(text) = text(&file)? else {
            continue;
        };
        let settings: Value = serde_json::from_str(&text).ok().context(UNREADABLE)?;
        let mut add = |listed: &Value| {
            let names = listed.as_object().into_iter().flat_map(|all| all.keys());
            servers.extend(names.map(|name| rule_name(name)));
        };
        add(&settings["mcpServers"]);
        for (project, settings) in settings["projects"].as_object().into_iter().flatten() {
            if same_folder(project, folder) {
                add(&settings["mcpServers"]);
            }
        }
    }
    ensure!(servers.len() <= SERVERS + CONNECTORS.len(), UNREADABLE);
    let rules: Vec<_> = servers
        .iter()
        .flat_map(|server| {
            tools
                .iter()
                .map(move |tool| format!("mcp__{server}__{tool}"))
        })
        .collect();
    line.push(format!("--allowedTools={}", rules.join(",")));
    Ok(line)
}

/// Claude Code writes a server like this in its rules.
fn rule_name(server: &str) -> String {
    let letter = |c: char| match c {
        c if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') => c,
        _ => '_',
    };
    server.chars().map(letter).collect()
}

pub(super) fn same_folder(written: &str, folder: &Path) -> bool {
    let plain = |path: &str| {
        let path = path.replace('\\', "/");
        let path = path.strip_prefix("//?/").unwrap_or(&path);
        let path = path.trim_end_matches('/');
        match cfg!(windows) {
            true => path.to_lowercase(),
            false => path.to_owned(),
        }
    };
    plain(written) == plain(&folder.to_string_lossy())
}

/// Hermes can leave out its own tools and keep single servers. The tools of a
/// server follow the profile.
fn hermes(file: &Path, tools: &[&str]) -> Result<Vec<String>> {
    let servers = match text(file)? {
        Some(text) if !tools.is_empty() => hermes_servers(&text)?,
        _ => Vec::new(),
    };
    ensure!(servers.len() <= SERVERS, UNREADABLE);
    // Its own list of steps is the one toolset that touches nothing.
    let mut sets = vec!["todo".to_owned()];
    sets.extend(servers.iter().map(|name| format!("mcp-{name}")));
    Ok(vec!["--toolsets".into(), sets.join(",")])
}

/// The names below `mcp_servers:`, in the form in which Hermes writes them.
fn hermes_servers(text: &str) -> Result<Vec<String>> {
    let mut lines = text.lines().skip_while(|line| {
        line.split_once(':')
            .is_none_or(|(key, _)| key != "mcp_servers")
    });
    let Some(first) = lines.next() else {
        return Ok(Vec::new());
    };
    let rest = first.split_once(':').map_or("", |(_, rest)| rest).trim();
    if matches!(rest, "{}" | "null" | "~") {
        return Ok(Vec::new());
    }
    ensure!(rest.is_empty() || rest.starts_with('#'), UNREADABLE);
    let mut names = Vec::new();
    let mut deep = None;
    for line in lines {
        let start = line.trim_start();
        if start.is_empty() || start.starts_with('#') {
            continue;
        }
        let indent = line.len() - start.len();
        if indent == 0 {
            break;
        }
        ensure!(!line[..indent].contains('\t'), UNREADABLE);
        if indent > *deep.get_or_insert(indent) {
            continue;
        }
        ensure!(Some(indent) == deep, UNREADABLE);
        let name = start.split_once(':').context(UNREADABLE)?.0.trim();
        let name = name.trim_matches(['"', '\'']);
        ensure!(plain(name), UNREADABLE);
        names.push(name.to_owned());
    }
    Ok(names)
}

fn grok(file: &Path, tools: &[&str]) -> Result<Vec<String>> {
    let mut line: Vec<String> = [
        "--permission-mode",
        "dontAsk",
        "--tools",
        "",
        "--disable-web-search",
        "--no-subagents",
        "--no-memory",
    ]
    .map(str::to_owned)
    .into();
    if tools.is_empty() {
        line.push("--disallowedTools=mcp__*".into());
        return Ok(line);
    }
    let mut servers = BTreeMap::<String, Option<BTreeSet<String>>>::new();
    if let Some(text) = text(file)? {
        let settings: toml_edit::DocumentMut = text.parse().ok().context(UNREADABLE)?;
        if let Some(listed) = settings.get("mcp_servers") {
            for (name, server) in listed.as_table_like().context(UNREADABLE)?.iter() {
                ensure!(plain(name), UNREADABLE);
                if server.get("enabled").and_then(toml_edit::Item::as_bool) == Some(false) {
                    continue;
                }
                let own = match server.get("enabled_tools") {
                    None => None,
                    Some(listed) => {
                        let listed = listed.as_array().context(UNREADABLE)?.iter();
                        let listed = listed.map(|tool| tool.as_str().map(str::to_owned));
                        Some(
                            listed
                                .collect::<Option<BTreeSet<_>>>()
                                .context(UNREADABLE)?,
                        )
                    }
                };
                servers.insert(name.to_owned(), own);
            }
        }
    }
    ensure!(servers.len() <= SERVERS, UNREADABLE);
    let mut rules = Vec::new();
    for (name, own) in servers {
        for tool in tools {
            if own.as_ref().is_none_or(|own| own.contains(*tool)) {
                rules.push(format!("mcp__{name}__{tool}"));
            }
        }
    }
    if rules.is_empty() {
        line.push("--disallowedTools=mcp__*".into());
    } else {
        line.push(format!("--allowedTools={}", rules.join(",")));
    }
    Ok(line)
}

#[cfg(test)]
mod tests;
