//! Reads a service through an app of the person's own Codex connection, and no
//! model holds a tool of it. Togle talks to its own `codex app-server`, finds
//! the app and the few tools that read in its catalog, and calls them itself
//! for the account that the person chose. The model of the check only gets
//! what came back.
//!
//! A direct call skips what Codex itself checks before an agent uses an app, so
//! every one of those checks happens here. What can't be checked isn't called.

use super::{FEATURES, NO_SERVER, links::Account};
use crate::{local, services};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    time::{Duration, Instant},
};
use togle_session::{Provider, Service};

/// The longest answer that Togle reads from Codex.
const LINE: u64 = 4 * 1024 * 1024;
/// How much of what the app returned the model of the check gets.
const DATA: usize = 60_000;
/// How much of one text of a message or an event it gets.
const SNIPPET: usize = 600;
const WHOLE: Duration = Duration::from_secs(120);
const PAGES: usize = 10;
const SERVER: &str = "codex_apps";

/// An app that Togle knows how to read. Its ID and the names of its tools come
/// from the catalog of the app, and a call needs both to match.
pub(crate) struct App {
    pub id: &'static str,
    pub name: &'static str,
    /// What one of its accounts is called.
    pub account: &'static str,
    /// What the service is called where the settings have no server for it.
    what: &'static str,
    /// The tool that reads what a check needs.
    search: &'static str,
    /// The tool that says who is signed in.
    identity: &'static str,
}

const GMAIL: App = App {
    id: "connector_2128aebfecb84f64a069897515042a44",
    name: "Gmail",
    account: "mailbox",
    what: "mail",
    search: "gmail.search_emails",
    identity: "gmail.get_profile",
};
const CALENDAR: App = App {
    id: "connector_947e0d954944416db111db556030eea6",
    name: "Google Calendar",
    account: "calendar account",
    what: "calendars",
    search: "google_calendar.search_events",
    identity: "google_calendar.list_calendars",
};

pub(crate) fn app_for(service: Service) -> Option<&'static App> {
    match service {
        Service::Email => Some(&GMAIL),
        Service::Calendar => Some(&CALENDAR),
        _ => None,
    }
}

/// Everything that a read needs.
pub(crate) struct Ask {
    pub app: &'static App,
    pub service: Service,
    pub program: PathBuf,
    pub home: PathBuf,
    /// An empty folder, so that no project adds settings.
    pub folder: PathBuf,
    /// The settings of `codex app-server`.
    pub settings: Vec<String>,
    /// The time that a calendar check covers.
    pub from: String,
    pub to: String,
    /// The account that the person chose.
    pub bound: Option<Account>,
    /// The scope and digest of the account that earlier checks verified.
    pub verified: Option<(String, String)>,
    /// A server of the profile verified this check before Togle noted which
    /// one, and a server is on. Where there is no app, it goes on reading there.
    pub server_before: bool,
}

#[derive(Debug)]
pub(crate) enum Answer {
    /// What the app returned from the chosen account.
    Read {
        /// Boxed, so that the answers that stop a read stay small.
        account: Box<Account>,
        data: String,
        /// How many entries the list holds, when Togle saw all of it.
        whole: Option<usize>,
    },
    /// The person has to say which account the check reads.
    Choose {
        accounts: Vec<Account>,
        changed: bool,
    },
    /// The app wasn't read. Without words, this Codex couldn't be asked.
    Not {
        notice: Option<String>,
        /// Another try may work.
        passes: bool,
    },
}

/// Reads on a thread of its own.
pub(crate) fn fetch(ask: Ask) -> std::io::Result<Receiver<Answer>> {
    let (tell, told) = sync_channel(1);
    std::thread::Builder::new()
        .name("togle-app-read".into())
        .spawn(move || {
            let _ = tell.send(read(&ask).unwrap_or_else(|stop| stop));
        })?;
    Ok(told)
}

impl App {
    fn not(&self, words: &str) -> Answer {
        Answer::Not {
            notice: Some(words.replace("{app}", self.name)),
            passes: false,
        }
    }

    /// The settings have no server for the service and no app either. The
    /// window knows these words by how they begin.
    fn absent(&self, rest: &str) -> Answer {
        let what = self.what;
        self.not(&format!(
            "{NO_SERVER}{what} in this profile’s Codex settings, {rest}"
        ))
    }

    fn slow(&self) -> Answer {
        Answer::Not {
            notice: Some(format!("{} didn’t answer. Try again shortly.", self.name)),
            passes: true,
        }
    }

    fn lacks(&self) -> Answer {
        self.not("This profile’s {app} app doesn’t have the tool that Togle needs to read it.")
    }

    fn doubt(&self) -> Answer {
        self.not("Togle couldn’t confirm that the {app} tool only reads, so it didn’t call it.")
    }

    fn off(&self) -> Answer {
        self.not(
            "This profile’s settings turn off the {app} tool that Togle needs, so Togle doesn’t call it.",
        )
    }

    fn identity(&self) -> Answer {
        self.not("Togle can’t tell which account the {app} app reads, so it didn’t read it.")
    }

    fn arguments(&self) -> Answer {
        self.not(
            "This version of the {app} app asks for something Togle doesn’t know, so Togle didn’t call it.",
        )
    }

    fn failed(&self, stop: Stop) -> Answer {
        match stop {
            Stop::Gone => Answer::Not {
                notice: None,
                passes: false,
            },
            // The request or its method is unknown to this version.
            Stop::Refused(-32602..=-32600) => self.not(
                "This version of Codex can’t read {app} the way Togle needs. Update it and check again.",
            ),
            Stop::Late | Stop::Refused(_) => self.slow(),
        }
    }
}

enum Stop {
    Gone,
    Late,
    Refused(i64),
}

/// Togle's own app server, for this read only.
struct Codex {
    child: Child,
    input: ChildStdin,
    lines: Receiver<Value>,
    next: u64,
    until: Instant,
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
}

impl Codex {
    /// Every answer has to come within `wait` of the start.
    fn start(
        program: &Path,
        settings: &[String],
        folder: &Path,
        home: &Path,
        wait: Duration,
    ) -> Option<Self> {
        let mut command = Command::new(program);
        command
            .arg("app-server")
            .args(settings)
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for (name, value) in local::environment(Some((Provider::Codex, home))).ok()? {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn().ok()?;
        #[cfg(windows)]
        let job = {
            use std::os::windows::io::AsRawHandle;
            match crate::process::process_job(child.as_raw_handle(), Some(Provider::Codex)) {
                Ok(job) => job,
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        };
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let (tell, lines) = sync_channel(16);
        let started = output.is_some_and(|output| {
            std::thread::Builder::new()
                .name("togle-app-read-lines".into())
                .spawn(move || listen(output, tell))
                .is_ok()
        });
        match input {
            Some(input) if started => Some(Self {
                child,
                input,
                lines,
                next: 0,
                until: Instant::now() + wait,
                #[cfg(windows)]
                _job: job,
            }),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                None
            }
        }
    }

    /// Says who asks. Nothing else is answered before.
    fn hello(&mut self) -> Result<(), Stop> {
        let version = env!("CARGO_PKG_VERSION");
        let client = json!({"name": "togle", "title": "Togle", "version": version});
        let params = json!({"clientInfo": client, "capabilities": {"experimentalApi": true}});
        self.call("initialize", params)?;
        self.send(&json!({"method": "initialized"}))
    }

    /// Whether an organization sets rules for this Codex.
    fn managed(&mut self) -> Result<bool, Stop> {
        let rules = self.call("configRequirements/read", Value::Null)?;
        Ok(rules.get("requirements") != Some(&Value::Null))
    }

    fn send(&mut self, message: &Value) -> Result<(), Stop> {
        let mut line = message.to_string();
        line.push('\n');
        self.input
            .write_all(line.as_bytes())
            .and_then(|()| self.input.flush())
            .map_err(|_| Stop::Gone)
    }

    /// The result of one request. A request of Codex gets no consent.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, Stop> {
        let id = self.next;
        self.next += 1;
        let mut request = json!({"method": method, "id": id});
        if !params.is_null() {
            request["params"] = params;
        }
        self.send(&request)?;
        loop {
            let left = self.until.saturating_duration_since(Instant::now());
            let mut said = self.lines.recv_timeout(left).map_err(|error| match error {
                RecvTimeoutError::Timeout => Stop::Late,
                RecvTimeoutError::Disconnected => Stop::Gone,
            })?;
            if said.get("method").is_some() {
                if let Some(asked) = said.get("id") {
                    let refusal = json!({"code": -32601, "message": "Togle grants nothing"});
                    self.send(&json!({"id": asked, "error": refusal}))?;
                }
            } else if said["id"] == json!(id) {
                if let Some(error) = said.get("error") {
                    return Err(Stop::Refused(error["code"].as_i64().unwrap_or_default()));
                }
                return Ok(said["result"].take());
            }
        }
    }
}

impl Drop for Codex {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn listen(output: impl Read, tell: SyncSender<Value>) {
    let mut output = BufReader::new(output);
    let mut line = Vec::new();
    loop {
        line.clear();
        match (&mut output).take(LINE).read_until(b'\n', &mut line) {
            Ok(read) if read > 0 && (line.ends_with(b"\n") || (read as u64) < LINE) => {
                if let Ok(value) = serde_json::from_slice(&line)
                    && tell.send(value).is_err()
                {
                    return;
                }
            }
            _ => return,
        }
    }
}

/// What the catalog and the app's own list say about its tools.
struct Catalog {
    app: &'static App,
    tools: BTreeMap<String, Value>,
    summaries: Vec<Value>,
}

struct Tool {
    name: &'static str,
    /// Every name under which the settings of the person can mean this tool.
    names: Vec<String>,
    schema: Value,
    meta: Value,
    destructive: bool,
    open_world: bool,
}

impl Catalog {
    /// A tool of this app that both lists call one that only reads.
    fn tool(&self, name: &'static str) -> Result<Tool, Answer> {
        let app = self.app;
        let found = self.tools.get(name).ok_or_else(|| app.lacks())?;
        let notes = &found["annotations"];
        let connector = found["_meta"]["connector_id"].as_str();
        if found["name"] != name
            || connector != Some(app.id)
            || notes["readOnlyHint"] != true
            || notes["destructiveHint"] == true
        {
            return Err(app.doubt());
        }
        let short = name.rsplit('.').next().unwrap_or(name);
        let meant = |value: &Value| value.as_str().is_some_and(|it| it == name || it == short);
        let summary = self
            .summaries
            .iter()
            .find(|summary| meant(&summary["name"]) || meant(&summary["title"]))
            .ok_or_else(|| app.doubt())?;
        if summary["isReadOnly"] != true {
            return Err(app.doubt());
        }
        if summary["isEnabled"] != true {
            return Err(app.off());
        }
        let mut names = vec![name.to_owned(), short.to_owned()];
        for title in [&found["title"], &summary["title"], &summary["name"]] {
            names.extend(title.as_str().map(str::to_owned));
        }
        Ok(Tool {
            name,
            names,
            schema: found["inputSchema"].clone(),
            meta: found["_meta"].clone(),
            destructive: notes["destructiveHint"].as_bool().unwrap_or(true),
            open_world: notes["openWorldHint"].as_bool().unwrap_or(true),
        })
    }

    /// The connections that any tool of this app names.
    fn links(&self) -> BTreeSet<&str> {
        let mut links = BTreeSet::new();
        for tool in self.tools.values() {
            let meta = &tool["_meta"];
            links.extend(meta["link_id"].as_str());
            let accounts = meta["link_accounts"].as_array().into_iter().flatten();
            links.extend(accounts.filter_map(|account| account["link_id"].as_str()));
        }
        links.retain(|link| !link.is_empty());
        links
    }
}

/// The person's own settings for one tool, as Codex applies them for a model.
fn permitted(apps: &Value, tool: &Tool, app: &App, link: &str) -> Result<(), Answer> {
    let (own, rest) = (&apps[app.id], &apps["_default"]);
    let setting = |name: &str| own[name].as_bool().or_else(|| rest[name].as_bool());
    if setting("enabled") == Some(false) {
        return Err(
            app.not("{app} is turned off for this profile in Codex, so Togle doesn’t read it.")
        );
    }
    let named: Vec<&Value> = tool
        .names
        .iter()
        .filter_map(|name| own["tools"].get(name))
        .collect();
    if named.iter().any(|tool| tool["enabled"] == false) {
        return Err(app.off());
    }
    // Nobody is there to approve a read that waits for it.
    let mode = named
        .iter()
        .find_map(|tool| tool["approval_mode"].as_str())
        .or_else(|| own["links"][link]["default_tools_approval_mode"].as_str())
        .or_else(|| own["default_tools_approval_mode"].as_str())
        .or_else(|| rest["default_tools_approval_mode"].as_str());
    if mode == Some("prompt") || named.iter().any(|tool| tool["approval_mode"] == "prompt") {
        return Err(app.not(
            "This profile’s settings ask for your approval before {app} is read, and nobody is there to give it. Togle doesn’t read it.",
        ));
    }
    if named.iter().any(|tool| tool["enabled"] == true) {
        return Ok(());
    }
    let shut = own["default_tools_enabled"] == false
        || tool.destructive && setting("destructive_enabled") == Some(false)
        || tool.open_world && setting("open_world_enabled") == Some(false);
    if shut { Err(app.off()) } else { Ok(()) }
}

/// Only what the tool says it takes. Nothing when a needed value has no place,
/// or the tool asks for one that Togle doesn't have.
fn fill(schema: &Value, known: &[(&str, Value)], needed: &[&str]) -> Option<Value> {
    let takes = schema["properties"].as_object()?;
    let filled: Map<String, Value> = known
        .iter()
        .filter(|(name, _)| takes.contains_key(*name))
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect();
    let mut asked = schema["required"].as_array().into_iter().flatten();
    let complete = needed.iter().all(|name| filled.contains_key(*name))
        && asked.all(|name| name.as_str().is_some_and(|name| filled.contains_key(name)));
    complete.then_some(Value::Object(filled))
}

/// The accounts that the catalog names for a tool that takes one.
fn accounts(app: &App, service: Service, tool: &Tool) -> Vec<Account> {
    let mut seen = BTreeSet::new();
    let listed = tool.meta["link_accounts"].as_array().into_iter().flatten();
    listed
        .filter_map(|account| {
            let said = |name: &str| account[name].as_str().unwrap_or_default().trim().to_owned();
            let (link, profile) = (said("link_id"), said("profile_id"));
            let address = said("profile_email");
            // Without either, nothing tells one account from another.
            if link.is_empty() || profile.is_empty() && address.is_empty() {
                return None;
            }
            let name = [address.clone(), said("profile_name"), said("link_name")]
                .into_iter()
                .find(|name| !name.is_empty())
                .unwrap_or_else(|| "Unnamed account".into());
            seen.insert(link.clone()).then(|| {
                let mut account = Account {
                    link,
                    profile,
                    address,
                    name,
                    tenant: String::new(),
                };
                account.tenant = tenant(app, service, &account);
                account
            })
        })
        .collect()
}

/// The ID under which the reports of this account are verified.
fn tenant(app: &App, service: Service, account: &Account) -> String {
    // A primary calendar has the address of its account as its ID.
    if service == Service::Calendar && !account.address.is_empty() {
        return account.address.clone();
    }
    let said = [&account.profile, &account.address, &account.link]
        .into_iter()
        .find(|said| !said.is_empty());
    let said = format!("{}\n{}", app.id, said.map_or("", |said| said));
    let mut tenant = services::digest("codex-app-account", &said);
    tenant.truncate(40);
    format!("app-{tenant}")
}

/// Every object and list below this value.
fn walk<'a>(value: &'a Value, see: &mut impl FnMut(&'a str, &'a Value)) {
    match value {
        Value::Object(object) => {
            for (name, value) in object {
                see(name, value);
                walk(value, see);
            }
        }
        Value::Array(values) => {
            for value in values {
                see("", value);
                walk(value, see);
            }
        }
        _ => {}
    }
}

/// The addresses that an answer about who is signed in gives.
fn signed_in(service: Service, said: &Value) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut see = |value: &Value| {
        let text = value.as_str().filter(|text| text.contains('@'));
        found.extend(text.map(str::to_lowercase));
    };
    if service == Service::Calendar {
        // The primary calendar of an account has its address as its ID.
        let mut primary = |value: &Value| {
            if value["primary"] == true || value["is_primary"] == true {
                see(&value["id"]);
                see(&value["calendar_id"]);
            }
        };
        primary(said);
        walk(said, &mut |_, value| primary(value));
    } else {
        walk(said, &mut |name, value| {
            if matches!(name, "email" | "emailAddress" | "email_address") {
                see(value);
            }
        });
    }
    found
}

/// What a call returned, as data.
fn returned(app: &App, mut result: Value) -> Result<Value, Answer> {
    if result["isError"] == true {
        let failed = &result["_meta"]["_codex_apps"]["connector_auth_failure"];
        return Err(if failed.is_null() {
            app.slow()
        } else {
            app.not(
                "{app} didn’t accept the sign-in. Connect it again with /apps in a Codex terminal.",
            )
        });
    }
    // Only an answer with named fields can be trimmed to what a report needs.
    // It comes as such, or as JSON in a text.
    let prose = || {
        app.not(
            "The {app} app answered in a form that Togle can’t trim, so Togle didn’t pass it to the agent.",
        )
    };
    let fields = result.get_mut("structuredContent").map(Value::take);
    let mut answer = match fields.unwrap_or_default() {
        Value::Null => {
            let parts = result["content"].as_array().ok_or_else(|| app.slow())?;
            let texts = parts.iter().filter_map(|part| part["text"].as_str());
            let mut values = texts
                .map(serde_json::from_str::<Value>)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| prose())?;
            // Parts without any text can't stand for an empty answer.
            if values.is_empty() && !parts.is_empty() {
                return Err(prose());
            }
            // One text is the answer itself, with its list and its next page.
            match values.len() {
                1 => values.swap_remove(0),
                _ => Value::Array(values),
            }
        }
        fields => fields,
    };
    unpack(&mut answer);
    match answer {
        Value::String(_) => Err(prose()),
        answer => Ok(answer),
    }
}

/// How many entries the whole list holds. None when the answer doesn't name
/// its list, or doesn't say that no page follows it.
fn whole(service: Service, found: &Value) -> Option<usize> {
    let lists: &[&str] = match service {
        Service::Calendar => &["events", "items"],
        _ => &["emails", "messages", "threads", "items"],
    };
    let list = lists.iter().find_map(|name| found[*name].as_array())?;
    let next = [
        "next_page_token",
        "nextPageToken",
        "next_cursor",
        "nextCursor",
    ];
    let mut next = next.iter().filter_map(|name| found.get(*name)).peekable();
    next.peek()?;
    let last = next.all(|next| next.is_null() || next.as_str() == Some(""));
    let more = ["has_more", "hasMore", "truncated"];
    let more = more.iter().any(|name| found[*name] == true);
    // A report leaves out what was cancelled.
    let listed = list.iter().filter(|entry| entry["status"] != "cancelled");
    (last && !more).then(|| listed.count())
}

/// Some apps put JSON into a text field. It is trimmed like the rest.
fn unpack(value: &mut Value) {
    match value {
        Value::Object(object) => object.values_mut().for_each(unpack),
        Value::Array(values) => values.iter_mut().for_each(unpack),
        Value::String(text) if text.trim_start().starts_with(['{', '[']) => {
            if let Ok(mut inner) = serde_json::from_str(text) {
                unpack(&mut inner);
                *value = inner;
            }
        }
        _ => {}
    }
}

/// Takes out of an answer what no report needs, because the model gets the rest
/// and its history keeps it: the names of connections, further addresses,
/// files and whole texts.
fn trim(value: &mut Value) {
    match value {
        Value::Object(object) => {
            let snippet = object.contains_key("snippet");
            object.retain(|name, _| {
                !matches!(
                    name.as_str(),
                    "link_id"
                        | "link_accounts"
                        | "profile_id"
                        | "_meta"
                        | "to"
                        | "cc"
                        | "bcc"
                        | "reply_to"
                        | "recipients"
                        | "headers"
                        | "payload"
                        | "raw"
                        | "html"
                        | "html_body"
                        | "body_html"
                        | "attachments"
                        | "inline_images"
                        | "attendees"
                        | "organizer"
                        | "creator"
                        | "description"
                        | "conference_data"
                        | "conferenceData"
                        | "hangoutLink"
                ) && !(snippet && name == "body")
            });
            object.values_mut().for_each(trim);
        }
        Value::Array(values) => values.iter_mut().for_each(trim),
        Value::String(text) => text.truncate(text.floor_char_boundary(SNIPPET)),
        _ => {}
    }
}

/// Whether the limits that Togle passed hold in the settings that count.
fn limited(config: &Value) -> bool {
    let off = |name: &str| config["features"][name] == false;
    // Codex reports the list also when it is empty.
    let servers = config["mcp_servers"].as_object();
    ["hooks", "plugins", "shell_tool"].into_iter().all(off)
        && servers.is_some_and(|servers| servers.values().all(|server| server["enabled"] == false))
}

const MANAGED: &str = "Your organization manages this profile’s Codex, so Togle can’t hold the account terminal to reading and doesn’t open it. Details shows what each check said.";
const UNASKED: &str = "Togle couldn’t check this Codex’s rules, so it didn’t open the account terminal. Try again shortly.";
const LOOSE: &str = "Togle couldn’t turn off this Codex’s other tools, so it didn’t open the account terminal. Details shows what each check said.";

/// What an account's terminal has to know of its Codex before it opens.
pub(crate) struct View {
    pub program: PathBuf,
    pub home: PathBuf,
    pub folder: PathBuf,
    /// The terminal's limits, as `codex app-server` takes them.
    pub settings: Vec<String>,
}

impl View {
    /// Whether every limit of the terminal holds. What an organization sets can
    /// outrank the command line, so nothing managed opens, and Codex has to
    /// report each limit itself. The words say why it stays closed.
    pub fn held(&self) -> Result<(), &'static str> {
        let (program, folder) = (&self.program, &self.folder);
        let wait = Duration::from_secs(20);
        let codex = Codex::start(program, &self.settings, folder, &self.home, wait);
        let mut codex = codex.ok_or(UNASKED)?;
        codex.hello().map_err(|_| UNASKED)?;
        if codex.managed().map_err(|_| UNASKED)? {
            return Err(MANAGED);
        }
        let cwd = folder.to_string_lossy();
        let mut said = codex
            .call("config/read", json!({"includeLayers": true, "cwd": cwd}))
            .map_err(|_| UNASKED)?;
        let layers = said["layers"].take();
        let managed = |layer: &Value| {
            let kind = layer["name"]["type"].as_str().unwrap_or_default();
            let kind = kind.to_ascii_lowercase();
            let set = layer["config"].as_object();
            (kind.contains("managed") || kind == "mdm") && set.is_some_and(|set| !set.is_empty())
        };
        if layers.as_array().ok_or(UNASKED)?.iter().any(managed) {
            return Err(MANAGED);
        }
        let config = &said["config"];
        let off = |name: &&str| config["features"][*name] == false;
        let held = limited(config)
            && FEATURES.iter().all(off)
            && config["sandbox_mode"] == "read-only"
            && config["approval_policy"] == "never"
            && config["web_search"] == "disabled"
            && config["notify"].as_array().is_some_and(Vec::is_empty);
        held.then_some(()).ok_or(LOOSE)
    }
}

fn read(ask: &Ask) -> Result<Answer, Answer> {
    let app = ask.app;
    let gone = || app.failed(Stop::Gone);
    let failed = |stop| app.failed(stop);
    let (program, home) = (&ask.program, &ask.home);
    let codex = Codex::start(program, &ask.settings, &ask.folder, home, WHOLE);
    let mut codex = codex.ok_or_else(gone)?;
    codex.hello().map_err(|_| gone())?;

    // An organization can have rules for single tools. They can't be read back,
    // so nothing managed is read.
    if codex.managed().map_err(failed)? {
        return Err(app.not(
            "Your organization manages this profile’s Codex, and Togle can’t check its rules for apps. Togle doesn’t read {app} through it.",
        ));
    }
    let folder = ask.folder.to_string_lossy();
    let mut config = codex
        .call(
            "config/read",
            json!({"includeLayers": false, "cwd": folder}),
        )
        .map_err(failed)?;
    let config = config["config"].take();
    if !limited(&config) {
        return Err(
            app.not("Togle couldn’t turn off this profile’s other tools, so it didn’t read {app}.")
        );
    }
    // Where there is no app to read through, the server that verified the check
    // may be there under a name that Togle can't tell.
    let absent = |rest: String| match ask.server_before {
        true => Answer::Not {
            notice: None,
            passes: false,
        },
        false => app.absent(&rest),
    };
    let kind = match ask.service {
        Service::Calendar => "calendar",
        _ => "mail",
    };
    let none = || {
        absent(format!(
            "and its Codex has no {0} app. Connect {0} with /apps in a Codex terminal or add a {kind} server to the profile, then check again.",
            app.name
        ))
    };
    if config["features"]["apps"] == false {
        return Err(absent(format!(
            "and apps are turned off there, so Togle can’t read {} either. Turn apps on or add a {kind} server to the profile, then check again.",
            app.name
        )));
    }
    let thread = codex
        .call(
            "thread/start",
            json!({"cwd": folder, "sandbox": "read-only", "approvalPolicy": "never",
                "ephemeral": true}),
        )
        .map_err(failed)?;
    let thread = thread["thread"]["id"]
        .as_str()
        .ok_or_else(|| app.slow())?
        .to_owned();

    let installed = codex
        .call(
            "app/installed",
            json!({"threadId": thread, "forceRefresh": true}),
        )
        .map_err(failed)?;
    let mine = installed["apps"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|found| found["id"] == app.id)
        .ok_or_else(none)?;
    if mine["enabled"] != true {
        return Err(
            app.not("{app} is turned off for this profile in Codex, so Togle doesn’t read it.")
        );
    }
    let mut details = codex
        .call(
            "app/read",
            json!({"appIds": [app.id], "threadId": thread, "includeTools": true}),
        )
        .map_err(failed)?;
    let summaries = details["apps"]
        .as_array_mut()
        .and_then(|apps| apps.iter_mut().find(|found| found["id"] == app.id))
        .and_then(|found| found["toolSummaries"].as_array_mut())
        .map(std::mem::take)
        .ok_or_else(|| app.doubt())?;

    let mut tools = BTreeMap::new();
    let mut cursor = Value::Null;
    for _ in 0..PAGES {
        let mut page = codex
            .call(
                "mcpServerStatus/list",
                json!({"threadId": thread, "serverName": SERVER, "connectorId": app.id,
                    "detail": "toolsAndAuthOnly", "cursor": cursor}),
            )
            .map_err(failed)?;
        for server in page["data"].as_array_mut().into_iter().flatten() {
            if server["name"] == SERVER
                && let Some(listed) = server["tools"].as_object_mut()
            {
                tools.extend(std::mem::take(listed));
            }
        }
        cursor = page["nextCursor"].take();
        if cursor.is_null() {
            break;
        }
    }
    let catalog = Catalog {
        app,
        tools,
        summaries,
    };
    let apps = &config["apps"];
    let search = catalog.tool(app.search)?;
    let named = search.schema["properties"].get("link_id").is_some();

    let call = |codex: &mut Codex, tool: &Tool, arguments: Value| {
        let request = json!({"threadId": thread, "server": SERVER, "tool": tool.name,
            "arguments": arguments});
        let result = codex
            .call("mcpServer/tool/call", request)
            .map_err(|stop| match stop {
                Stop::Refused(_) => app.slow(),
                stop => app.failed(stop),
            })?;
        returned(app, result)
    };
    // Who is signed in, asked with the tool for that.
    let who = |codex: &mut Codex, link: &str| -> Result<BTreeSet<String>, Answer> {
        let tool = catalog.tool(app.identity)?;
        permitted(apps, &tool, app, link)?;
        let known = [("link_id", json!(link)), ("max_results", json!(250))];
        let known = &known[usize::from(link.is_empty())..];
        let arguments = fill(&tool.schema, known, &[]).ok_or_else(|| app.arguments())?;
        Ok(signed_in(ask.service, &call(codex, &tool, arguments)?))
    };

    let listed = if named {
        accounts(app, ask.service, &search)
    } else {
        // No call can name an account here, so there has to be one only, and a
        // read has to say which one it is.
        let links = catalog.links();
        if links.len() > 1 {
            return Err(app.not(
                "The {app} app has more than one account, and Togle can’t choose which one a read uses. It doesn’t read it.",
            ));
        }
        let link = links.into_iter().next().unwrap_or_default().to_owned();
        let mut found = who(&mut codex, "")?.into_iter();
        let (Some(address), None) = (found.next(), found.next()) else {
            return Err(app.identity());
        };
        let mut account = Account {
            link,
            profile: String::new(),
            name: address.clone(),
            address,
            tenant: String::new(),
        };
        account.tenant = tenant(app, ask.service, &account);
        vec![account]
    };
    if listed.is_empty() {
        return Err(app.identity());
    }

    let account = match &ask.bound {
        Some(bound) if listed.iter().any(|account| account.is(bound)) => bound.clone(),
        Some(_) => {
            return Err(Answer::Choose {
                accounts: listed,
                changed: true,
            });
        }
        None => {
            // One account that earlier checks verified needs no new choice.
            let verified = ask.verified.as_ref().and_then(|(scope, digest)| {
                let [one] = listed.as_slice() else {
                    return None;
                };
                [&one.tenant, &one.profile]
                    .into_iter()
                    .find(|id| !id.is_empty() && services::digest(scope, id) == *digest)
                    .map(|id| Account {
                        tenant: id.clone(),
                        ..one.clone()
                    })
            });
            match verified {
                Some(account) => account,
                // Nothing here could switch to the account that was verified.
                None if !named && ask.verified.is_some() => {
                    return Err(app.not(
                        "The {app} app is signed in to another account than the one this check verified before, so Togle didn’t read it.",
                    ));
                }
                None => {
                    return Err(Answer::Choose {
                        accounts: listed,
                        changed: false,
                    });
                }
            }
        }
    };

    permitted(apps, &search, app, &account.link)?;
    // The mailbox itself has the last word on whose it is, when it can be
    // asked. The person may have turned that tool off.
    if named
        && !account.address.is_empty()
        && let Ok(tool) = catalog.tool(app.identity)
        && permitted(apps, &tool, app, &account.link).is_ok()
    {
        // Without the link, Codex answers for an account of its own choice.
        let several = listed.len() > 1 || catalog.links().len() > 1;
        if several && tool.schema["properties"].get("link_id").is_none() {
            return Err(app.not(
                "The {app} app has more than one account, and its tool for the signed-in account can’t be told which one. Togle didn’t read it.",
            ));
        }
        if let Ok(found) = who(&mut codex, &account.link)
            && !found.is_empty()
            && !found.contains(&account.address.to_lowercase())
        {
            return Err(Answer::Choose {
                accounts: listed,
                changed: true,
            });
        }
    }

    let (mut known, mut needed): (Vec<(&str, Value)>, Vec<&str>) =
        if ask.service == Service::Calendar {
            // The verified calendar by its ID, so that no other one is read.
            let calendar = if account.address.is_empty() {
                "primary"
            } else {
                &account.address
            };
            (
                vec![
                    ("time_min", json!(ask.from)),
                    ("time_max", json!(ask.to)),
                    ("calendar_id", json!(calendar)),
                    ("max_results", json!(50)),
                ],
                vec!["time_min", "time_max", "calendar_id"],
            )
        } else {
            (
                vec![
                    ("query", json!("newer_than:14d in:inbox")),
                    ("max_results", json!(20)),
                ],
                vec!["query"],
            )
        };
    if named {
        known.push(("link_id", json!(account.link)));
        needed.push("link_id");
    }
    let arguments = fill(&search.schema, &known, &needed).ok_or_else(|| app.arguments())?;
    let mut found = call(&mut codex, &search, arguments)?;
    let mut whole = whole(ask.service, &found);
    trim(&mut found);
    let mut data = found.to_string();
    if data.len() > DATA {
        data.truncate(data.floor_char_boundary(DATA));
        whole = None;
    }
    Ok(Answer::Read {
        account: Box::new(account),
        data,
        whole,
    })
}
