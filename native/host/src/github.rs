//! Asks the GitHub CLI of this computer about one repository. The questions
//! are fixed and only read. They go out as a list of arguments and never
//! through a shell. The answers are text from strangers, so only counts,
//! names and short titles go on. The sign-in stays with GitHub CLI: Togle
//! neither reads nor shows it.
use crate::{local, usage::Running};
use anyhow::Result;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use togle_session::github::{Trouble, is_repository};

mod project;
#[cfg(feature = "geni-api")]
pub(crate) use project::repositories;

/// One question may take this long, and all of them together the second time.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 6 } else { 20 });
const ALTOGETHER: Duration = Duration::from_secs(120);
/// The most that one answer may bring.
const MOST: usize = 512 * 1024;
const COMPLAINT: usize = 8 * 1024;
const PULLS: usize = 20;
/// So many of them are opened to see their checks.
const OPENED: usize = 6;
const TITLE: usize = 160;
const NAME: usize = 80;

/// A name that is safe as an argument and in an address.
struct Branch(String);

impl Branch {
    fn new(name: &str) -> Option<Self> {
        let safe = |b: u8| {
            b.is_ascii_graphic() && !b"~^:?*[\\\"'`$&|;<>(){}!%#".contains(&b) || !b.is_ascii()
        };
        let fine = !name.is_empty()
            && name.len() <= 200
            && !name.starts_with(['-', '/', '.'])
            && !name.ends_with(['/', '.'])
            && !name.contains("..")
            && !name.contains("//")
            && !name.contains("@{")
            && name.bytes().all(safe)
            && !name.chars().any(char::is_control);
        fine.then(|| Self(name.to_owned()))
    }

    /// One part of an address, whatever the name has in it.
    fn part(&self) -> String {
        use std::fmt::Write;
        let mut text = String::new();
        for byte in self.0.bytes() {
            match byte {
                b if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') => {
                    text.push(b.into());
                }
                b => _ = write!(text, "%{b:02X}"),
            }
        }
        text
    }
}

/// Everything that Togle ever asks.
enum Question<'a> {
    Repository,
    PullRequests,
    /// The ones that wait for a review of the person.
    ForReview,
    PullRequest(u64),
    Runs(&'a Branch),
    Checks(&'a Branch),
    Releases,
}

impl Question<'_> {
    fn arguments(&self, repository: &str) -> Vec<String> {
        debug_assert!(is_repository(repository));
        let from = format!("--repo=github.com/{repository}");
        let list = |command: [&str; 2], rest: &[&str]| -> Vec<String> {
            let rest = rest.iter().map(|word| (*word).to_owned());
            let start = command.map(str::to_owned).into_iter();
            start.chain([from.clone()]).chain(rest).collect()
        };
        let read = |path: String, only: &str| -> Vec<String> {
            let words = ["api", "--hostname=github.com", "--method=GET"];
            let only = format!("--jq={only}");
            let words = words.map(str::to_owned).into_iter();
            words.chain([only, path]).collect()
        };
        match self {
            Self::Repository => read(
                format!("repos/{repository}"),
                "{id,full_name,default_branch}",
            ),
            Self::PullRequests => list(
                ["pr", "list"],
                &[
                    "--state=open",
                    &format!("--limit={PULLS}"),
                    "--json=number,title,author,isDraft,reviewDecision,updatedAt",
                ],
            ),
            Self::ForReview => list(
                ["pr", "list"],
                &[
                    "--search=is:open review-requested:@me",
                    &format!("--limit={PULLS}"),
                    "--json=number,title,author,isDraft,reviewDecision,updatedAt",
                ],
            ),
            Self::PullRequest(number) => {
                let mut words = list(["pr", "view"], &["--json=statusCheckRollup"]);
                words.push(number.to_string());
                words
            }
            Self::Runs(branch) => list(
                ["run", "list"],
                &[
                    &format!("--branch={}", branch.0),
                    "--limit=10",
                    "--json=databaseId,workflowName,displayTitle,status,conclusion,createdAt",
                ],
            ),
            Self::Checks(branch) => read(
                format!(
                    "repos/{repository}/commits/{}/check-runs?per_page=50",
                    branch.part()
                ),
                "[.check_runs[]|{name,status,conclusion}]",
            ),
            Self::Releases => list(
                ["release", "list"],
                &[
                    "--limit=3",
                    "--json=tagName,name,isDraft,isPrerelease,publishedAt",
                ],
            ),
        }
    }
}

#[derive(Deserialize)]
struct Opened {
    id: u64,
    full_name: String,
    default_branch: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pull {
    number: u64,
    title: String,
    author: Option<Author>,
    #[serde(default)]
    is_draft: bool,
    review_decision: Option<String>,
    updated_at: Option<String>,
}

#[derive(Clone, Deserialize)]
struct Author {
    login: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rollup {
    status_check_rollup: Option<Vec<One>>,
}

/// A check run has a name with a conclusion, and an older kind of status has
/// a context with a state.
#[derive(Deserialize)]
struct One {
    name: Option<String>,
    context: Option<String>,
    status: Option<String>,
    conclusion: Option<String>,
    state: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    database_id: u64,
    workflow_name: String,
    display_title: String,
    status: String,
    conclusion: Option<String>,
    created_at: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Release {
    tag_name: String,
    name: Option<String>,
    #[serde(default)]
    is_draft: bool,
    #[serde(default)]
    is_prerelease: bool,
    published_at: Option<String>,
}

#[derive(Default, Serialize, PartialEq, Eq, Debug)]
struct Checks {
    passed: usize,
    running: usize,
    stopped: usize,
    failed: Vec<String>,
}

impl Checks {
    fn of(all: &[One]) -> Self {
        let mut found = Self::default();
        for one in all {
            let state = [&one.conclusion, &one.state, &one.status];
            let state = state.into_iter().flatten().find(|word| !word.is_empty());
            match state.map(|word| word.to_ascii_lowercase()).as_deref() {
                Some("success" | "neutral" | "skipped") => found.passed += 1,
                Some("failure" | "error" | "timed_out" | "action_required" | "startup_failure") => {
                    let name = one.name.as_ref().or(one.context.as_ref());
                    let name = name.map_or("check", String::as_str);
                    found.failed.push(short(name, NAME));
                }
                Some("cancelled" | "stale") => found.stopped += 1,
                // An unknown word never counts as passed.
                _ => found.running += 1,
            }
        }
        found.failed.sort();
        found
    }
}

/// What the agent gets, and what Togle already knows about it.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    /// The number of the repository. It stays when the name changes.
    pub account: String,
    /// Plain JSON with short texts.
    pub data: String,
    /// The address of each entry.
    pub links: BTreeMap<String, String>,
    /// Something failed or waits for the person.
    pub attention: bool,
}

/// Text of a stranger as one short line.
fn short(text: &str, most: usize) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    let plain: String = text
        .chars()
        .map(|c| if hidden(c) { ' ' } else { c })
        .collect();
    let mut plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if plain.len() > most {
        plain.truncate(plain.floor_char_boundary(most));
        plain.push('…');
    }
    crate::credentials::redacted(&plain, most + 3)
}

/// Asks everything about the repository, one question after the other.
pub(crate) fn look(program: &Path, repository: &str) -> Result<Found, Trouble> {
    if !is_repository(repository) {
        return Err(Trouble::NoAccess);
    }
    let until = Instant::now() + ALTOGETHER;
    let ask = |question: Question<'_>| {
        let left = until.saturating_duration_since(Instant::now());
        ask(program, &question.arguments(repository), left.min(PATIENCE))
    };
    let opened: Opened = read(&ask(Question::Repository)?)?;
    if !opened.full_name.eq_ignore_ascii_case(repository) {
        return Err(Trouble::Moved);
    }
    // The repository is open, so a refusal is about this one question.
    let ask = |question: Question<'_>| {
        ask(question).map_err(|trouble| match trouble {
            Trouble::NoAccess => Trouble::Withheld,
            other => other,
        })
    };
    let waiting: Vec<Pull> = read(&ask(Question::ForReview)?)?;
    let open: Vec<Pull> = read(&ask(Question::PullRequests)?)?;
    let mut links = BTreeMap::new();
    let page = format!("https://github.com/{repository}");
    let mut attention = false;

    let mut pulls = Vec::new();
    let mine = |number: u64| waiting.iter().any(|pull| pull.number == number);
    let others = open.iter().filter(|pull| !mine(pull.number));
    for (at, pull) in waiting.iter().chain(others).take(PULLS).enumerate() {
        if pull.number == 0 {
            return Err(Trouble::Unreadable);
        }
        let checks = if at < OPENED {
            let found: Rollup = read(&ask(Question::PullRequest(pull.number))?)?;
            Some(Checks::of(&found.status_check_rollup.unwrap_or_default()))
        } else {
            None
        };
        let id = format!("pull-{}", pull.number);
        links.insert(id.clone(), format!("{page}/pull/{}", pull.number));
        attention |= mine(pull.number)
            || checks
                .as_ref()
                .is_some_and(|checks| !checks.failed.is_empty());
        pulls.push(serde_json::json!({
            "id": id,
            "number": pull.number,
            "title": short(&pull.title, TITLE),
            "author": pull.author.as_ref().map(|one| short(&one.login, NAME)),
            "draft": pull.is_draft,
            "waitsForYourReview": mine(pull.number),
            "review": pull.review_decision.as_ref().map(|word| short(word, NAME)),
            "updated": pull.updated_at.as_ref().map(|at| short(at, NAME)),
            "checks": checks,
        }));
    }

    let branch = opened.default_branch.as_deref().map(|name| {
        let branch = Branch::new(name).ok_or(Trouble::Unreadable)?;
        let checks: Vec<One> = read(&ask(Question::Checks(&branch))?)?;
        let runs: Vec<Run> = read(&ask(Question::Runs(&branch))?)?;
        Ok((branch, Checks::of(&checks), runs))
    });
    let branch = match branch.transpose()? {
        None => None,
        Some((branch, checks, runs)) => {
            links.insert("branch".into(), format!("{page}/actions"));
            attention |= !checks.failed.is_empty();
            let mut seen = Vec::new();
            for run in runs {
                let id = format!("run-{}", run.database_id);
                links.insert(
                    id.clone(),
                    format!("{page}/actions/runs/{}", run.database_id),
                );
                let result = run.conclusion.filter(|word| !word.is_empty());
                seen.push(serde_json::json!({
                    "id": id,
                    "workflow": short(&run.workflow_name, NAME),
                    "title": short(&run.display_title, TITLE),
                    "result": short(&result.unwrap_or(run.status), NAME),
                    "started": run.created_at.map(|at| short(&at, NAME)),
                }));
            }
            Some(serde_json::json!({
                "id": "branch", "name": short(&branch.0, NAME), "checks": checks, "runs": seen,
            }))
        }
    };
    let releases: Vec<Release> = read(&ask(Question::Releases)?)?;
    let releases: Vec<_> = releases
        .iter()
        .take(3)
        .map(|one| {
            serde_json::json!({
                "tag": short(&one.tag_name, NAME),
                "name": one.name.as_ref().map(|name| short(name, TITLE)),
                "draft": one.is_draft,
                "early": one.is_prerelease,
                "published": one.published_at.as_ref().map(|at| short(at, NAME)),
            })
        })
        .collect();
    let data = serde_json::json!({
        "repository": repository,
        "pullRequests": pulls,
        "defaultBranch": branch,
        "releases": releases,
    });
    Ok(Found {
        account: format!("repository-{}", opened.id),
        data: data.to_string(),
        links,
        attention,
    })
}

fn read<T: DeserializeOwned>(answer: &[u8]) -> Result<T, Trouble> {
    serde_json::from_slice(answer).map_err(|_| Trouble::Unreadable)
}

/// GitHub CLI on this computer. A made-up one stands in for it in a test, and
/// a build for tests never finds the real one.
fn program() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("TOGLE_NATIVE_GH") {
        return Some(PathBuf::from(path)).filter(|path| path.is_absolute() && path.is_file());
    }
    if cfg!(test) || !local::accounts::enabled() {
        return None;
    }
    #[cfg(windows)]
    let (name, more) = {
        let folder = std::env::var_os("ProgramFiles").map(PathBuf::from);
        ("gh.exe", folder.map(|folder| folder.join("GitHub CLI")))
    };
    #[cfg(unix)]
    let (name, more) = ("gh", None);
    let more: Vec<_> = more.into_iter().collect();
    local::programs::find(name, &more)
}

/// Runs GitHub CLI once. It can't ask anything back, and it ends with
/// everything it started when the time is over.
fn ask(program: &Path, words: &[String], patience: Duration) -> Result<Vec<u8>, Trouble> {
    let (code, answer, complaint) = run(program, words, patience)?;
    if code == Some(0) {
        return Ok(answer);
    }
    Err(trouble(code, &complaint))
}

type Ended = (Option<i32>, Vec<u8>, String);

fn run(program: &Path, words: &[String], patience: Duration) -> Result<Ended, Trouble> {
    let until = Instant::now() + patience;
    if patience.is_zero() {
        return Err(Trouble::Slow);
    }
    let broken = |_| Trouble::Unreadable;
    // It would take a repository from the folder it starts in.
    let folder = crate::codex::dev_home().map_err(|_| Trouble::Unreadable)?;
    let mut command = Command::new(program);
    command.args(words).current_dir(folder);
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    for name in local::ambient_credentials() {
        command.env_remove(name);
    }
    // These would name another place, print the sign-in or wait for a person.
    for name in [
        "GH_HOST",
        "GH_REPO",
        "GH_DEBUG",
        "DEBUG",
        "GH_FORCE_TTY",
        "GH_PAGER",
        "PAGER",
    ] {
        command.env_remove(name);
    }
    for name in [
        "GH_PROMPT_DISABLED",
        "GH_NO_UPDATE_NOTIFIER",
        "GH_NO_EXTENSION_UPDATE_NOTIFIER",
        "GH_SPINNER_DISABLED",
        "NO_COLOR",
    ] {
        command.env(name, "1");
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
    let mut child = command.spawn().map_err(|_| Trouble::Missing)?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let mut running = Running::new(child).map_err(|_| Trouble::Unreadable)?;
    let answer = start("togle-github-answer", stdout, MOST + 1).map_err(broken)?;
    let complaint = start("togle-github-errors", stderr, COMPLAINT).map_err(broken)?;
    let left = || until.saturating_duration_since(Instant::now());
    let answer = answer.recv_timeout(left()).map_err(|_| Trouble::Slow)?;
    if answer.len() > MOST {
        return Err(Trouble::Unreadable);
    }
    let complaint = complaint.recv_timeout(left()).map_err(|_| Trouble::Slow)?;
    let code = running.code(until).ok_or(Trouble::Slow)?;
    Ok((
        code,
        answer,
        String::from_utf8_lossy(&complaint).into_owned(),
    ))
}

/// Reads one pipe up to a limit.
fn start(
    name: &str,
    pipe: Option<impl Read + Send + 'static>,
    most: usize,
) -> std::io::Result<mpsc::Receiver<Vec<u8>>> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let mut text = Vec::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(most as u64).read_to_end(&mut text);
            }
            let _ = tx.send(text);
        })?;
    Ok(rx)
}

/// Its own words never go on, because they can hold anything.
fn trouble(code: Option<i32>, complaint: &str) -> Trouble {
    let words = complaint.to_ascii_lowercase();
    let says = |all: &[&str]| all.iter().any(|one| words.contains(one));
    if says(&["rate limit", "http 429", "abuse detection"]) {
        Trouble::Limited
    } else if code == Some(4) || says(&["http 401", "gh auth login", "bad credentials"]) {
        Trouble::SignedOut
    } else if says(&[
        "http 403",
        "http 404",
        "http 451",
        "could not resolve to a repository",
    ]) {
        Trouble::NoAccess
    } else if says(&["http 5", "deadline exceeded", "timeout", "timed out"]) {
        Trouble::Slow
    } else if says(&[
        "error connecting",
        "dial tcp",
        "no such host",
        "connection refused",
        "connection reset",
        "network is unreachable",
        "tls handshake",
        "proxyconnect",
    ]) {
        Trouble::Offline
    } else {
        Trouble::Unreadable
    }
}

/// What this computer has. It is looked up in the background, because
/// GitHub CLI asks GitHub whether the sign-in still counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    Missing,
    SignedOut,
    Ready,
}

#[derive(Default)]
pub(crate) struct Lookup {
    seen: Option<(Instant, Tool)>,
    asked: Option<mpsc::Receiver<Tool>>,
}

impl Lookup {
    /// The newest answer. None before the first one.
    pub fn tool(&mut self, look: bool) -> Option<Tool> {
        if let Some(asked) = &self.asked {
            match asked.try_recv() {
                Ok(tool) => {
                    self.seen = Some((Instant::now(), tool));
                    self.asked = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.asked = None,
            }
        }
        let fresh = self.seen.as_ref().is_some_and(|(at, tool)| {
            let good = if *tool == Tool::Ready { 300 } else { 10 };
            at.elapsed() < Duration::from_secs(good)
        });
        if look && !fresh && self.asked.is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            let work = move || {
                let _ = tx.send(signed_in());
            };
            let name = "togle-github-sign-in".into();
            if std::thread::Builder::new().name(name).spawn(work).is_ok() {
                self.asked = Some(rx);
            }
        }
        self.seen.as_ref().map(|(_, tool)| tool.clone())
    }
}

/// The answer names the account, so only its end counts.
fn signed_in() -> Tool {
    let Some(program) = program() else {
        return Tool::Missing;
    };
    let words = ["auth", "status", "--hostname=github.com"].map(str::to_owned);
    match run(&program, &words, PATIENCE) {
        Ok((Some(0), ..)) => Tool::Ready,
        Err(Trouble::Missing) => Tool::Missing,
        _ => Tool::SignedOut,
    }
}

/// Starts to look at the repository. The answer comes later.
pub(crate) fn fetch(repository: String) -> Result<mpsc::Receiver<Result<Found, Trouble>>> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("togle-github".into())
        .spawn(move || {
            let found = program().map_or(Err(Trouble::Missing), |gh| look(&gh, &repository));
            let _ = tx.send(found);
        })?;
    Ok(rx)
}

#[cfg(test)]
pub(crate) mod tests;
