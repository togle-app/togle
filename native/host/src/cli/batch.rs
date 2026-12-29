//! Scheduled CLI invocations use each program's single-response mode. They
//! never type into an interactive user's pane or require a second agent.
use super::{
    reading::{self, Rights},
    *,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError, sync_channel},
    },
    time::{Duration, Instant},
};

const MAX_REPLY: usize = 128 * 1024;
const DEADLINE: Duration = Duration::from_secs(30 * 60);
/// The longest event of a run that keeps its conversation that Togle reads.
const MAX_EVENT: u64 = 4 * 1024 * 1024;

pub(crate) struct Batch {
    program: PathBuf,
    home: PathBuf,
    // Service and meeting inputs and raw replies must not enter ordinary agent history.
    path: Option<PathBuf>,
    initial: Archive,
    reader: Option<Receiver<Result<String>>>,
    response: Option<Result<String>>,
    started: Instant,
    worker: Option<Child>,
    /// What an agent with limits says when it can’t start.
    complaint: Arc<Mutex<String>>,
    failed: Option<Instant>,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
    /// Set when Codex keeps the conversation of this run, with the one that the
    /// run goes on with.
    keep: Option<Option<String>>,
    /// The conversation that Codex named.
    thread: Arc<Mutex<Option<String>>>,
    /// The server of each tool call of this run, by the ID of the call.
    calls: Arc<Mutex<BTreeMap<String, String>>>,
}

impl Batch {
    pub fn new(
        id: u64,
        profile: AgentProfile,
        folder: PathBuf,
        job: u64,
        title: String,
        private: bool,
    ) -> Result<Self> {
        let account = crate::local::account(profile.provider, &profile.id)?;
        account.prepare()?;
        let home = account.home;
        let program = crate::local::executable(profile.provider)
            .with_context(|| format!("Install {} on this host first", profile.provider.label()))?;
        ensure!(
            folder.is_absolute() && folder.is_dir(),
            "The scheduled project is unavailable"
        );
        let path = crate::codex::dev_home()?
            .join(DIRECTORY)
            .join(format!("{id}.json"));
        fs::create_dir_all(path.parent().context("Missing scheduled data directory")?)?;
        ensure!(
            !crate::save::exists(&path)?,
            "The scheduled session ID already exists"
        );
        let initial = Archive {
            session: Session {
                id,
                pid: 0,
                folder,
                parent: None,
                ended: false,
                codex_profile: None,
                label: Some(title),
                sign_in: false,
                waiting: 0,
                commands_running: false,
                new_turn: None,
                agent_status: None,
                working: true,
                background_job: Some(job),
                account_agent: false,
                queued_start: false,
                can_resume: false,
                legacy_chat: false,
                cli: Some(profile),
                updated_at: now_millis(),
                imported: None,
                outside: None,
                program: None,
            },
            draft: Draft::default(),
            messages: Vec::new(),
            progress: Default::default(),
            queue: Vec::new(),
            delivered_replies: Vec::new(),
            context_usage: None,
            next: 0,
            next_review: 0,
            resume: None,
            empty_start: None,
            imported_images: BTreeMap::new(),
            native_images: BTreeMap::new(),
            legacy_loaded: false,
            copied_messages: 0,
            binding: None,
        };
        let path = if private {
            None
        } else {
            persist(&path, &initial)?;
            Some(path)
        };
        Ok(Self {
            program,
            home,
            path,
            initial,
            reader: None,
            response: None,
            started: Instant::now(),
            worker: None,
            complaint: Arc::default(),
            failed: None,
            #[cfg(windows)]
            job: None,
            keep: None,
            thread: Arc::default(),
            calls: Arc::default(),
        })
    }

    /// Codex keeps the conversation of this run, and goes on with `thread` when
    /// there is one. Call it before [`Batch::send`]. Other programs ignore it.
    /// A run whose agent holds tools isn't kept, because its history would
    /// hold all that they return.
    pub fn keep_conversation(&mut self, thread: Option<String>) -> Result<()> {
        ensure!(self.reader.is_none(), "This schedule already started");
        ensure!(
            thread.as_deref().is_none_or(is_thread),
            "Togle can’t read the saved conversation of this check."
        );
        self.keep = Some(thread);
        Ok(())
    }

    /// Gives up the conversation that this run was to keep, before it starts.
    pub fn keep_nothing(&mut self) {
        if self.reader.is_none() {
            self.keep = None;
        }
    }

    /// Whether Codex keeps the conversation of this run: `None` until the run
    /// starts.
    pub fn kept(&self) -> Option<bool> {
        self.reader.as_ref().map(|_| self.keep.is_some())
    }

    /// The servers of the profile that this run called a tool of.
    pub fn called(&self) -> Vec<String> {
        let Ok(calls) = self.calls.lock() else {
            return Vec::new();
        };
        let servers: BTreeSet<_> = calls.values().cloned().collect();
        servers.into_iter().collect()
    }

    /// The conversation of a run that keeps one, as soon as Codex has named it.
    /// Nothing after a run that couldn't open the one it was given.
    pub fn conversation(&self) -> Option<String> {
        // A run that isn’t kept names its conversation too, and nothing can go
        // on with that one.
        self.keep.as_ref()?;
        self.thread.lock().ok()?.clone()
    }

    pub fn archived(&self) -> bool {
        self.path.is_some()
    }

    pub fn session(&self) -> &Session {
        &self.initial.session
    }

    pub fn chat(&self) -> Chat {
        let mut chat = self.initial.snapshot();
        chat.working = true;
        chat.disconnected = false;
        chat.notice = Some("This scheduled task is running.".into());
        chat
    }

    pub fn completed_session(&self) -> Session {
        Session {
            ended: true,
            working: false,
            pid: 0,
            updated_at: now_millis(),
            ..self.initial.session.clone()
        }
    }

    pub fn uses_home(&self, home: &Path) -> bool {
        self.home == home
    }

    pub fn send(&mut self, prompt: String, rights: Rights) -> Result<()> {
        ensure!(self.reader.is_none(), "This schedule already started");
        let provider = self
            .initial
            .session
            .cli
            .as_ref()
            .context("Missing CLI profile")?
            .provider;
        let reads = matches!(rights, Rights::Reading(tools) if !tools.is_empty());
        if reads {
            self.keep = None;
        }
        let folder = &self.initial.session.folder;
        let (folder, limits) = match rights {
            Rights::Profile => (folder.clone(), None),
            Rights::Reading(tools) => (
                reading::folder(provider, folder)?,
                Some(reading::arguments(provider, &self.home, folder, tools)?),
            ),
        };
        let mut command = Command::new(&self.program);
        command.current_dir(folder);
        for (name, value) in crate::local::environment(Some((provider, &self.home)))? {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        // A run that may call tools says which servers it called.
        let told = provider == Provider::Codex && (reads || self.keep.is_some());
        command.stdout(Stdio::piped()).stderr(match limits {
            Some(_) => Stdio::piped(),
            None => Stdio::null(),
        });
        match provider {
            Provider::Grok => {
                command
                    .args(["-p", "--output-format", "plain"])
                    .args(limits.into_iter().flatten())
                    .stdin(Stdio::piped());
            }
            Provider::Antigravity => {
                command
                    .args([
                        "--input-format",
                        "stream-json",
                        "--output-format",
                        "stream-json",
                        "--no-server",
                    ])
                    .args(limits.into_iter().flatten())
                    .stdin(Stdio::piped());
            }
            Provider::Claude => {
                command
                    .args(["--print", "--output-format", "text"])
                    .args(limits.into_iter().flatten())
                    .stdin(Stdio::piped());
            }
            Provider::Hermes => {
                // Togle keeps the answer. "tool" leaves the run out of the
                // list of conversations.
                command
                    .args(["chat", "--query-file", "-", "--oneshot", "--source", "tool"])
                    .args(limits.into_iter().flatten())
                    .stdin(Stdio::piped());
            }
            Provider::Codex => {
                // One non-interactive result. Keep instructions off the command
                // line and take no input lease.
                let own = || ["--sandbox", "read-only", "--ephemeral"].map(str::to_owned);
                let limits = limits.unwrap_or_else(|| own().into());
                command
                    .arg("exec")
                    .args(exec_line(limits, self.keep.as_ref(), told))
                    .stdin(Stdio::piped());
            }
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
        if let Some(path) = &self.path {
            self.initial.push(ChatMessage {
                meta: togle_session::ChatMeta::saved(now_millis(), true),
                id: "task".into(),
                text: prompt.clone(),
                user: true,
                images: Vec::new(),
                sender: None,
            });
            persist(path, &self.initial)?;
        }
        self.worker = Some(
            command
                .spawn()
                .context("Could not open the scheduled CLI")?,
        );
        let child = self.worker.as_mut().context("The scheduled CLI exited")?;
        self.initial.session.pid = child.id();
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            self.job = Some(crate::process::process_job(
                child.as_raw_handle(),
                Some(provider),
            )?);
        }
        if let Some(mut stderr) = child.stderr.take() {
            let complaint = self.complaint.clone();
            std::thread::Builder::new()
                .name("togle-scheduled-cli-errors".into())
                .spawn(move || {
                    let mut start = Vec::new();
                    let _ = (&mut stderr).take(8 * 1024).read_to_end(&mut start);
                    if let Ok(mut complaint) = complaint.lock() {
                        *complaint = String::from_utf8_lossy(&start).into_owned();
                    }
                    // The program must not wait for somebody to read the rest.
                    let _ = std::io::copy(&mut stderr, &mut std::io::sink());
                })?;
        }
        let (tx, rx) = sync_channel(1);
        let mut stdin = child.stdin.take();
        let stdout = child
            .stdout
            .take()
            .context("Missing scheduled CLI output")?;
        let thread = self.thread.clone();
        let calls = self.calls.clone();
        std::thread::Builder::new()
            .name("togle-scheduled-cli".into())
            .spawn(move || {
                let answer = (|| {
                    if let Some(mut stdin) = stdin.take() {
                        if provider == Provider::Antigravity {
                            let mut payload = serde_json::to_vec(&serde_json::json!({
                                "event": "user",
                                "message": {"content": prompt}
                            }))?;
                            payload.push(b'\n');
                            stdin.write_all(&payload)?;
                        } else {
                            stdin.write_all(prompt.as_bytes())?;
                        }
                    }
                    let mut text = String::new();
                    if provider == Provider::Antigravity {
                        text = agy_events(stdout)?;
                    } else if told {
                        text = events(stdout, &thread, &calls)?;
                    } else {
                        stdout
                            .take((MAX_REPLY + 1) as u64)
                            .read_to_string(&mut text)?;
                    }
                    ensure!(text.len() <= MAX_REPLY, "The agent response exceeds 128 KB");
                    ensure!(
                        !text.trim().is_empty(),
                        "The CLI exited without a response. Verify its sign-in in Terminal."
                    );
                    Ok(text)
                })();
                let _ = tx.send(answer);
            })?;
        self.reader = Some(rx);
        self.started = Instant::now();
        Ok(())
    }

    pub fn poll(&mut self) -> Result<Option<String>> {
        ensure!(
            self.started.elapsed() < DEADLINE,
            "The scheduled CLI timed out"
        );
        let child = self
            .worker
            .as_mut()
            .context("The scheduled CLI is unavailable")?;
        let Some(status) = child.try_wait()? else {
            // A response larger than the read limit can block the writer.
            if self.response.is_none()
                && let Some(reader) = &self.reader
                && let Ok(response) = reader.try_recv()
            {
                self.response = Some(response);
            }
            // Its output ends a moment before the program does, and how it
            // ends says more than an empty answer.
            if let Some(response) = self.response.take_if(|response| response.is_err()) {
                let failed = *self.failed.get_or_insert_with(Instant::now);
                if failed.elapsed() >= Duration::from_secs(1) {
                    return response.map(Some);
                }
                self.response = Some(response);
            }
            return Ok(None);
        };
        if !status.success() {
            // Its last words can arrive after its end. A program that it left
            // behind can keep the pipe open.
            let failed = *self.failed.get_or_insert_with(Instant::now);
            let reads = Arc::strong_count(&self.complaint) > 1;
            if reads && failed.elapsed() < Duration::from_secs(1) {
                return Ok(None);
            }
            let old = self
                .complaint
                .lock()
                .is_ok_and(|text| reading::too_old(&text));
            let name = self.initial.session.cli.as_ref();
            let name = name.map_or("The agent", |profile| profile.provider.label());
            ensure!(
                !old,
                "This version of {name} can’t be limited to reading. Update it and check again."
            );
            anyhow::bail!("The scheduled CLI exited with {status}. Check the profile in Terminal.");
        }
        let value = if let Some(value) = self.response.take() {
            value?
        } else {
            match self
                .reader
                .as_ref()
                .context("Missing scheduled response")?
                .try_recv()
            {
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => {
                    anyhow::bail!("The scheduled response was interrupted")
                }
                Ok(response) => response?,
            }
        };
        let Some(path) = &self.path else {
            return Ok(Some(value));
        };
        self.initial.session = self.completed_session();
        self.initial.push(ChatMessage {
            meta: togle_session::ChatMeta::saved(now_millis(), false),
            id: "answer".into(),
            text: value[..value.floor_char_boundary(24_000)].into(),
            user: false,
            images: Vec::new(),
            sender: None,
        });
        persist(path, &self.initial)?;
        Ok(Some(value))
    }
}

/// The words of one non-interactive Codex run after `exec`. The prompt comes on
/// stdin.
fn exec_line(mut line: Vec<String>, keep: Option<&Option<String>>, told: bool) -> Vec<String> {
    if keep.is_some() {
        line.retain(|word| word != "--ephemeral");
    }
    // Its events name the conversation and the servers that it called.
    if told {
        line.push("--json".into());
    }
    if let Some(Some(thread)) = keep {
        line.extend(["resume".into(), thread.clone()]);
    }
    line.push("-".into());
    line
}

/// Whether this is an ID as Codex gives one to a conversation.
fn is_thread(id: &str) -> bool {
    id.len() == 36 && !id.starts_with('-') && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// The answer of a run that prints its events. It notes the conversation that
/// the events name, and the server of each tool call that didn't fail.
fn events(
    output: impl Read,
    thread: &Mutex<Option<String>>,
    calls: &Mutex<BTreeMap<String, String>>,
) -> Result<String> {
    let mut output = BufReader::new(output);
    let mut line = Vec::new();
    let mut answer = String::new();
    loop {
        line.clear();
        let read = (&mut output).take(MAX_EVENT).read_until(b'\n', &mut line)?;
        if read == 0 {
            return Ok(answer);
        }
        // A tool can return more than Togle reads. The answer has an event of
        // its own.
        if read as u64 == MAX_EVENT && !line.ends_with(b"\n") {
            output.skip_until(b'\n')?;
            continue;
        }
        let Ok(event) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        if event["type"] == "thread.started"
            && let Some(id) = event["thread_id"].as_str().filter(|id| is_thread(id))
            && let Ok(mut thread) = thread.lock()
        {
            *thread = Some(id.to_owned());
        }
        if event["item"]["type"] == "mcp_tool_call"
            && let Some(id) = event["item"]["id"].as_str()
            && let Ok(mut calls) = calls.lock()
        {
            if event["item"]["status"] == "failed" {
                calls.remove(id);
            } else if let Some(server) = event["item"]["server"].as_str() {
                calls.insert(id.to_owned(), server.to_owned());
            }
        }
        if event["type"] == "item.completed"
            && event["item"]["type"] == "agent_message"
            && let Some(text) = event["item"]["text"].as_str()
        {
            text.clone_into(&mut answer);
        }
    }
}

/// The answer of an Antigravity CLI `stream-json` run.
fn agy_events(output: impl Read) -> Result<String> {
    let mut output = BufReader::new(output);
    let mut line = Vec::new();
    let mut answer = String::new();
    loop {
        line.clear();
        let read = (&mut output).take(MAX_EVENT).read_until(b'\n', &mut line)?;
        if read == 0 {
            return Ok(answer);
        }
        if read as u64 == MAX_EVENT && !line.ends_with(b"\n") {
            output.skip_until(b'\n')?;
            continue;
        }
        let Ok(event) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        if event["event"] == "result" {
            if let Some(status) = event["result"]["status"].as_str()
                && status != "SUCCESS"
            {
                anyhow::bail!("Antigravity CLI finished with status {status}");
            }
            if let Some(text) = event["result"]["response"].as_str() {
                text.clone_into(&mut answer);
            }
        }
    }
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

impl Drop for Batch {
    fn drop(&mut self) {
        if let Some(child) = &mut self.worker
            && !matches!(child.try_wait(), Ok(Some(_)))
        {
            #[cfg(unix)]
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests;
