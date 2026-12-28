//! A host with made-up work. It answers a window like the real one and
//! remembers what was asked.
use super::sample::Work;
use interprocess::local_socket::{Listener, ListenerOptions, prelude::*};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::Duration,
};
use togle_session::{Reply, read_frame, write_frame};

#[derive(Default)]
struct Log {
    asked: Vec<serde_json::Value>,
    unknown: Vec<String>,
    drawing: Vec<String>,
}

pub struct Host {
    pub endpoint: PathBuf,
    pub work: Arc<Mutex<Work>>,
    log: Arc<Mutex<Log>>,
    #[cfg(unix)]
    _folder: tempfile::TempDir,
}

impl Host {
    pub fn start(work: Work) -> Self {
        static STARTED: AtomicU32 = AtomicU32::new(0);
        let started = STARTED.fetch_add(1, Ordering::Relaxed);
        let number = format!("{}-{started}", std::process::id());
        #[cfg(windows)]
        let endpoint = PathBuf::from(format!("togle-tour-{number}"));
        #[cfg(unix)]
        let folder = crate::made_up_host::socket_folder();
        #[cfg(unix)]
        let endpoint = folder.path().join(format!("{number}.sock"));
        let mut listener = listen(&endpoint);
        let log = Arc::new(Mutex::new(Log::default()));
        let work = Arc::new(Mutex::new(work));
        let kept = (log.clone(), work.clone(), Arc::new(Mutex::new(())));
        let place = endpoint.clone();
        thread::spawn(move || {
            // The window opens its own connection first.
            let mut number = 0;
            loop {
                let Ok(mut stream) = listener.accept() else {
                    continue;
                };
                let (log, work, table) = kept.clone();
                if work.lock().unwrap().gone {
                    drop((stream, listener));
                    while work.lock().unwrap().gone {
                        thread::sleep(Duration::from_millis(50));
                    }
                    // A real host takes its old connections with it. Here the
                    // window has to let go of them first.
                    listener = loop {
                        match try_listen(&place) {
                            Ok(listener) => break listener,
                            Err(_) => thread::sleep(Duration::from_millis(50)),
                        }
                    };
                    number = 0;
                    continue;
                }
                let own = number == 0;
                number += 1;
                thread::spawn(move || {
                    while let Ok(Some(request)) = read_frame::<serde_json::Value>(&mut stream) {
                        if work.lock().unwrap().gone {
                            break;
                        }
                        let name = request["action"]["action"].as_str().unwrap_or_default();
                        if own && !BESIDE.contains(&name) {
                            log.lock().unwrap().drawing.push(name.to_owned());
                        }
                        let reply = answer(&request["action"], &log, &work, &table);
                        if write_frame(&mut stream, &Framed::new(&reply)).is_err() {
                            break;
                        }
                    }
                });
            }
        });
        Self {
            endpoint,
            work,
            log,
            #[cfg(unix)]
            _folder: folder,
        }
    }

    /// Every request of this kind so far.
    pub fn asked(&self, action: &str) -> Vec<String> {
        let log = self.log.lock().unwrap();
        let rows = log.asked.iter().filter(|row| row["action"] == action);
        rows.map(serde_json::Value::to_string).collect()
    }

    /// The kinds of all requests so far.
    pub fn names(&self) -> Vec<String> {
        let log = self.log.lock().unwrap();
        let names = log.asked.iter().filter_map(|row| row["action"].as_str());
        names.map(str::to_owned).collect()
    }

    /// What the window asked on its own connection, and so in a frame, that
    /// can wait for the session table.
    pub fn drawing(&self) -> Vec<String> {
        self.log.lock().unwrap().drawing.clone()
    }

    /// What this host has no answer for.
    pub fn unknown(&self) -> Vec<String> {
        self.log.lock().unwrap().unknown.clone()
    }
}

pub(crate) fn listen(endpoint: &Path) -> Listener {
    try_listen(endpoint).unwrap()
}

fn try_listen(endpoint: &Path) -> std::io::Result<Listener> {
    #[cfg(windows)]
    let name = {
        use interprocess::local_socket::GenericNamespaced;
        let name = endpoint.to_str().unwrap().to_owned();
        name.to_ns_name::<GenericNamespaced>().unwrap()
    };
    #[cfg(unix)]
    let name = {
        use interprocess::local_socket::GenericFilePath;
        let name = endpoint.to_owned().into_os_string();
        name.to_fs_name::<GenericFilePath>().unwrap()
    };
    ListenerOptions::new().name(name).create_sync()
}

/// The kind of a reply goes first, as a host writes it. Only then can its
/// data name things by their numbers.
#[derive(serde::Serialize)]
struct Framed<'a> {
    result: &'a serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<&'a serde_json::Value>,
}

impl<'a> Framed<'a> {
    fn new(reply: &'a serde_json::Value) -> Self {
        Self {
            result: &reply["result"],
            data: reply.get("data"),
        }
    }
}

/// The real host answers these beside its session table, see `links.rs` and
/// `terminals.rs` there. Everything else waits while the table is taken.
const BESIDE: &[&str] = &[
    "screen",
    "read",
    "acquire",
    "release",
    "input",
    "resize",
    "start_device_read",
    "start_device_history",
    "start_earlier_paired_chat",
    "start_device_chat_action",
    "start_paired_message",
    "start_paired_task_change",
    "start_paired_plans",
    "start_paired_agent_usage",
    "start_paired_service",
    "start_paired_project_tasks",
    "start_device_agent_request",
    "edit_paired_chat_draft",
    "device_read",
    "open_paired_terminal",
    "paired_terminal",
];

fn answer(
    action: &serde_json::Value,
    log: &Mutex<Log>,
    work: &Mutex<Work>,
    table: &Mutex<()>,
) -> serde_json::Value {
    let name = action["action"].as_str().unwrap_or_default().to_owned();
    // A slow start answers when its tour lets it.
    let starts = matches!(name.as_str(), "launch_profile" | "open_account_agent");
    while starts && work.lock().unwrap().changes.holds_start {
        thread::sleep(Duration::from_millis(20));
    }
    let _table = (!BESIDE.contains(&name.as_str())).then(|| table.lock().unwrap());
    if matches!(name.as_str(), "list" | "attention" | "device_setup") {
        let scan = work.lock().unwrap().scan;
        thread::sleep(scan);
    }
    let answer = work.lock().unwrap().answer(&name, action);
    let mut log = log.lock().unwrap();
    log.asked.push(action.clone());
    let reply = answer.unwrap_or_else(|| {
        if !log.unknown.contains(&name) {
            log.unknown.push(name.clone());
        }
        serde_json::json!({"result": "error", "data": "Not part of this tour."})
    });
    let written = serde_json::to_string(&Framed::new(&reply)).unwrap();
    if let Err(error) = serde_json::from_str::<Reply>(&written) {
        println!("the answer to {name} has a wrong form: {error}");
    }
    reply
}
