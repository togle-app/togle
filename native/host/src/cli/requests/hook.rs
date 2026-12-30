//! How Togle hears Claude Code ask. Claude Code posts each request to an
//! address on this computer and shows its own prompt at the same time. The
//! first answer counts. Every session has an address with a secret in it, so
//! a request is known to come from a Claude Code that Togle started.
use super::{Requests, claude::Request};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

/// How many seconds Claude Code waits for a person.
const WAITS: u64 = 3_600;
const HEAD: u64 = 16 * 1024;
const BODY: usize = 4 * 1024 * 1024;
/// The most requests that wait at once. The next one asks in the terminal.
const MOST: usize = 64;
const DIRECTORY: &str = "hooks";

struct Session {
    requests: Arc<Requests>,
    folder: PathBuf,
}

static SESSIONS: Mutex<BTreeMap<String, Session>> = Mutex::new(BTreeMap::new());
/// The port and the secret of this host.
static LISTENER: Mutex<Option<(u16, String)>> = Mutex::new(None);

fn random() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("Could not create a secret"))?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

fn listener(directory: &Path) -> Result<(u16, String)> {
    let mut open = LISTENER.lock().unwrap();
    if let Some(address) = &*open {
        return Ok(address.clone());
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let address = (listener.local_addr()?.port(), random()?);
    let secret = address.1.clone();
    thread::Builder::new()
        .name("togle-requests".into())
        .spawn(move || listen(&listener, &secret))?;
    // A host that was ended at once leaves its files behind. Their addresses
    // lead nowhere.
    for file in fs::read_dir(directory)?.flatten() {
        if file.path().extension().is_some_and(|kind| kind == "json") {
            let _ = fs::remove_file(file.path());
        }
    }
    *open = Some(address.clone());
    Ok(address)
}

/// Where the Claude Code of one session asks. It ends with the session.
pub(in crate::cli) struct Address {
    key: String,
    settings: PathBuf,
}

impl Address {
    /// `root` is Togle's own folder.
    pub fn open(root: &Path, folder: &Path, requests: &Arc<Requests>) -> Result<Self> {
        let directory = root.join(DIRECTORY);
        fs::create_dir_all(&directory)?;
        let (port, secret) = listener(&directory)?;
        let key = random()?;
        let url = format!("http://127.0.0.1:{port}/hook/{secret}/{key}/permission");
        let hook = json!({"type": "http", "url": url, "timeout": WAITS});
        let settings = json!({"hooks": {"PermissionRequest": [{"hooks": [hook]}]}});
        // Only this person can read the file.
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        file.write_all(settings.to_string().as_bytes())?;
        let path = directory.join(format!("{key}.json"));
        file.persist(&path)?;
        SESSIONS.lock().unwrap().insert(
            key.clone(),
            Session {
                requests: requests.clone(),
                folder: folder.to_owned(),
            },
        );
        Ok(Self {
            key,
            settings: path,
        })
    }

    #[cfg(feature = "geni-api")]
    pub(in crate::cli) fn attach_mail(&self, program: &str, endpoint: &str) -> Result<()> {
        ensure!(Path::new(program).is_absolute(), "Absolute helper required");
        let mut settings: Value = serde_json::from_slice(&fs::read(&self.settings)?)?;
        // Claude enforces a provider-side timeout even for asyncRewake.
        // Re-arm on each turn. Stay below a signed 32-bit millisecond timer.
        let timeout = 24 * 24 * 60 * 60;
        let wake = json!([{"hooks":[{"type":"command","command":program,"args":[endpoint,"togle","claude-mail"],"asyncRewake":true,"timeout":timeout}]}]);
        settings["hooks"]["SessionStart"] = wake.clone();
        settings["hooks"]["Stop"] = wake;
        let mut file =
            tempfile::NamedTempFile::new_in(self.settings.parent().context("Missing settings")?)?;
        file.write_all(settings.to_string().as_bytes())?;
        file.persist(&self.settings)?;
        Ok(())
    }
    pub fn arguments(&self) -> [String; 2] {
        [
            "--settings".into(),
            self.settings.to_string_lossy().into_owned(),
        ]
    }
}

impl Drop for Address {
    fn drop(&mut self) {
        SESSIONS.lock().unwrap().remove(&self.key);
        let _ = fs::remove_file(&self.settings);
    }
}

fn listen(listener: &TcpListener, secret: &str) {
    let open = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        if open.fetch_add(1, Ordering::AcqRel) >= MOST {
            open.fetch_sub(1, Ordering::AcqRel);
            continue;
        }
        let (secret, count) = (secret.to_owned(), open.clone());
        let started = thread::Builder::new()
            .name("togle-request".into())
            .spawn(move || {
                let _ = serve(&stream, &secret);
                count.fetch_sub(1, Ordering::AcqRel);
            });
        if started.is_err() {
            open.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

struct Head {
    path: String,
    length: usize,
    /// The client waits for a word before it sends a long body.
    asks_first: bool,
}

fn head(input: &mut impl BufRead) -> Result<Head> {
    let mut lines = input.take(HEAD);
    let mut line = String::new();
    lines.read_line(&mut line)?;
    let mut words = line.split_ascii_whitespace();
    ensure!(words.next() == Some("POST"), "Not a request");
    let path = words.next().context("Missing address")?.to_owned();
    let (mut length, mut asks_first) = (None, false);
    loop {
        line.clear();
        ensure!(lines.read_line(&mut line)? > 0, "The request ended early");
        let text = line.trim_end();
        if text.is_empty() {
            break;
        }
        let Some((name, value)) = text.split_once(':') else {
            continue;
        };
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().ok(),
            "expect" => asks_first = true,
            _ => {}
        }
    }
    Ok(Head {
        path,
        length: length.context("Missing length")?,
        asks_first,
    })
}

fn target(path: &str, secret: &str) -> Option<(Arc<Requests>, PathBuf)> {
    let rest = path.strip_prefix("/hook/")?.strip_prefix(secret)?;
    let key = rest.strip_prefix('/')?.strip_suffix("/permission")?;
    let sessions = SESSIONS.lock().unwrap();
    let session = sessions.get(key)?;
    Some((session.requests.clone(), session.folder.clone()))
}

/// It never clones the stream. On Windows, every program that the host starts
/// would hold the copy, and one that is killed resets the connection.
fn serve(mut stream: &TcpStream, secret: &str) -> Result<()> {
    let patience = Some(Duration::from_secs(10));
    stream.set_read_timeout(patience)?;
    stream.set_write_timeout(patience)?;
    let mut input = BufReader::new(stream);
    let Ok(head) = head(&mut input) else {
        return respond(stream, "400 Bad Request", "");
    };
    let Some((requests, folder)) = target(&head.path, secret) else {
        // Unread bytes would reset the connection before the answer arrives.
        let rest = head.length.min(BODY) as u64;
        std::io::copy(&mut input.take(rest), &mut std::io::sink())?;
        return respond(stream, "404 Not Found", "");
    };
    if head.length > BODY {
        return respond(stream, "413 Content Too Large", "");
    }
    if head.asks_first {
        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    let mut body = vec![0; head.length];
    input.read_exact(&mut body)?;
    let Ok(event) = serde_json::from_slice::<Value>(&body) else {
        return respond(stream, "400 Bad Request", "");
    };
    stream.set_nonblocking(true)?;
    let decision =
        Request::read(&event, &folder).and_then(|request| requests.wait(request, || left(stream)));
    stream.set_nonblocking(false)?;
    // Without a decision, Claude Code's own prompt decides.
    let answer = decision.map_or_else(String::new, |decision| {
        json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": decision}})
            .to_string()
    });
    respond(stream, "200 OK", &answer)
}

/// Claude Code hangs up when its own prompt was answered.
fn left(stream: &TcpStream) -> bool {
    match stream.peek(&mut [0]) {
        Ok(read) => read == 0,
        Err(error) => error.kind() != ErrorKind::WouldBlock,
    }
}

fn respond(mut stream: &TcpStream, status: &str, body: &str) -> Result<()> {
    let length = body.len();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    )?;
    Ok(stream.flush()?)
}

#[cfg(test)]
pub(in crate::cli) mod tests {
    use super::*;
    use std::time::Instant;
    use togle_session::Prompt;

    /// Claude Code, as far as it asks for permission.
    pub(in crate::cli) struct Asking(TcpStream);

    impl Asking {
        pub fn post(address: &Address, event: &Value) -> Self {
            let settings = fs::read(&address.settings).unwrap();
            let settings: Value = serde_json::from_slice(&settings).unwrap();
            let hook = &settings["hooks"]["PermissionRequest"][0]["hooks"][0];
            assert_eq!(hook["type"], "http");
            let url = hook["url"].as_str().unwrap();
            let (host, path) = url
                .strip_prefix("http://")
                .and_then(|rest| rest.split_once('/'))
                .unwrap();
            Self::send(host, &format!("/{path}"), &event.to_string())
        }

        fn send(host: &str, path: &str, body: &str) -> Self {
            let mut stream = TcpStream::connect(host).unwrap();
            let length = body.len();
            write!(
                stream,
                "POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Length: {length}\r\n\r\n{body}"
            )
            .unwrap();
            Self(stream)
        }

        fn read(mut self) -> (String, String) {
            self.0
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut text = String::new();
            self.0.read_to_string(&mut text).unwrap();
            let (head, body) = text.split_once("\r\n\r\n").unwrap();
            (head.lines().next().unwrap().to_owned(), body.to_owned())
        }

        /// The decision, if Togle made one.
        pub fn decision(self) -> Option<Value> {
            let (status, body) = self.read();
            assert_eq!(status, "HTTP/1.1 200 OK");
            let answer: Value = serde_json::from_str(&body).ok()?;
            Some(answer["hookSpecificOutput"]["decision"].clone())
        }
    }

    pub(in crate::cli) fn until(mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed().as_secs() < 5, "Nothing happened");
            thread::sleep(Duration::from_millis(5));
        }
    }

    pub(in crate::cli) fn runs(command: &str) -> Value {
        json!({"tool_name": "Bash", "tool_input": {"command": command}, "cwd": "/work/shop"})
    }

    #[test]
    fn a_posted_request_waits_for_the_person_and_brings_the_answer_back() {
        let root = tempfile::tempdir().unwrap();
        let requests = Arc::new(Requests::new(4, true));
        let address = Address::open(root.path(), Path::new("/work"), &requests).unwrap();
        let [flag, file] = address.arguments();
        assert_eq!(flag, "--settings");

        #[cfg(feature = "geni-api")]
        {
            let program = std::env::current_exe().unwrap();
            let before: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            address
                .attach_mail(program.to_str().unwrap(), "fixture")
                .unwrap();
            let after: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            assert_eq!(
                before["hooks"]["PermissionRequest"],
                after["hooks"]["PermissionRequest"]
            );
            for event in ["SessionStart", "Stop"] {
                let h = &after["hooks"][event][0]["hooks"][0];
                assert_eq!(h["asyncRewake"], true);
                assert_eq!(h["args"], json!(["fixture", "togle", "claude-mail"]));
                assert!((86_400..=2_147_483).contains(&h["timeout"].as_u64().unwrap()));
                assert_eq!(h["command"], json!(program));
            }
        }
        let asking = Asking::post(&address, &runs("cargo test"));
        until(|| !requests.pending(Path::new("/work")).is_empty());
        let pending = requests.pending(Path::new("/work"));
        assert_eq!(pending[0].id, 5);
        let Prompt::Command {
            command, folder, ..
        } = &pending[0].prompt
        else {
            panic!("not a command")
        };
        assert_eq!((&**command, &**folder), ("cargo test", "/work/shop"));
        assert_eq!(requests.decide(5, true, false).unwrap(), None);
        assert_eq!(asking.decision(), Some(json!({"behavior": "allow"})));
        // The answer is given once.
        assert!(requests.pending(Path::new("/work")).is_empty());
        assert!(requests.decide(5, true, false).is_err());

        // It was answered in the terminal: Claude Code hangs up.
        let asking = Asking::post(&address, &runs("cargo run"));
        until(|| !requests.pending(Path::new("/work")).is_empty());
        drop(asking);
        until(|| requests.pending(Path::new("/work")).is_empty());

        // The session ends. Nothing is allowed any more.
        let asking = Asking::post(&address, &runs("cargo doc"));
        until(|| !requests.pending(Path::new("/work")).is_empty());
        requests.close();
        assert_eq!(asking.decision(), None);
        drop(address);
        assert!(!Path::new(&file).exists());
    }

    #[test]
    fn only_the_right_address_is_heard() {
        let root = tempfile::tempdir().unwrap();
        let requests = Arc::new(Requests::new(0, true));
        let address = Address::open(root.path(), root.path(), &requests).unwrap();
        let (port, secret) = LISTENER.lock().unwrap().clone().unwrap();
        let host = format!("127.0.0.1:{port}");
        let right = format!("/hook/{secret}/{}/permission", address.key);
        let body = runs("cargo test").to_string();
        for (path, body, status) in [
            (format!("/hook/{secret}/{secret}/permission"), &*body, "404"),
            (right.replace(&secret, &address.key), &body, "404"),
            ("/".into(), &body, "404"),
            (right.clone(), "not JSON", "400"),
        ] {
            let (answer, _) = Asking::send(&host, &path, body).read();
            assert!(answer.contains(status), "{path}: {answer}");
        }
        // Something without a tool has nothing to decide.
        assert_eq!(Asking::send(&host, &right, "{}").decision(), None);
        assert!(requests.pending(root.path()).is_empty());
    }
}
