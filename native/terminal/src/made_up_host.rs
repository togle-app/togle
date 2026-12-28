//! A host for tests that answers by a rule. A rule can take its time, and
//! every connection has a thread of its own, like in the real host.
use crate::launcher::refresh::Window;
use eframe::egui::{Context, Pos2, RawInput, Rect, vec2};
use interprocess::local_socket::prelude::*;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_session::{Action, Cell, CellStyle, Frame, Reply, Request, Rgb, read_frame, write_frame};

/// Draws a frame like the window, which drops one that fails and goes on with
/// the next. Returns whether this one came to its end.
pub(crate) fn frame(ctx: &Context, draw: impl FnOnce(&Context)) -> bool {
    ctx.begin_pass(RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.))),
        ..RawInput::default()
    });
    let drawn = catch_unwind(AssertUnwindSafe(|| draw(ctx)));
    let _ = ctx.end_pass();
    drawn.is_ok()
}

/// The screen of a program. `|` is the cursor.
pub(crate) fn drawn(rows: &[&str]) -> Frame {
    let blank = Cell {
        style: CellStyle::default(),
        text: String::new(),
        foreground: Rgb(250, 250, 250),
        background: Rgb(20, 20, 20),
        selected: false,
    };
    let mut frame = Frame {
        rows: vec![vec![blank; 40]; 12],
        background: Rgb(20, 20, 20),
        cursor: None,
    };
    for (y, row) in rows.iter().enumerate() {
        let mut x = 0;
        for letter in row.chars() {
            if letter == '|' {
                frame.cursor = Some((x as u16, y as u16));
            } else {
                frame.rows[y][x].text = letter.into();
                x += 1;
            }
        }
    }
    frame
}

/// The box in which Codex takes a message.
pub(crate) fn codex_box() -> Frame {
    let line = "─".repeat(40);
    drawn(&["Done.", &line, "› |", &line, "  ? for shortcuts"])
}

pub(crate) struct MadeUpHost {
    pub endpoint: PathBuf,
    #[cfg(unix)]
    _folder: tempfile::TempDir,
}

/// The real client accepts sockets only in directories private to the user.
#[cfg(unix)]
pub(crate) fn socket_folder() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}

impl MadeUpHost {
    /// `answer` gets the number of the connection. Without a reply, that
    /// connection ends.
    pub fn start(answer: impl Fn(u64, Action) -> Option<Reply> + Send + Sync + 'static) -> Self {
        static STARTED: AtomicU64 = AtomicU64::new(0);
        let number = STARTED.fetch_add(1, Ordering::Relaxed);
        #[cfg(windows)]
        let endpoint = PathBuf::from(format!("togle-made-up-{}-{number}", std::process::id()));
        #[cfg(unix)]
        let folder = socket_folder();
        #[cfg(unix)]
        let endpoint = folder.path().join(format!("{number}.sock"));
        let listener = crate::launcher::listen(&endpoint);
        let answer = Arc::new(answer);
        thread::spawn(move || {
            for (number, stream) in listener.incoming().enumerate() {
                let Ok(mut stream) = stream else { continue };
                let answer = Arc::clone(&answer);
                thread::spawn(move || {
                    while let Ok(Some(request)) = read_frame::<Request>(&mut stream) {
                        let reply = match request.action {
                            Action::HostInfo => Some(info()),
                            action => answer(number as u64, action),
                        };
                        let Some(reply) = reply else { return };
                        if write_frame(&mut stream, &reply).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        Self {
            endpoint,
            #[cfg(unix)]
            _folder: folder,
        }
    }
}

/// A host that holds its answers until the test lets them go.
pub(crate) struct Held {
    host: MadeUpHost,
    state: Arc<(Mutex<Holding>, Condvar)>,
}

struct Holding {
    on: bool,
    /// The name of every request, as they came.
    asked: Vec<String>,
}

/// A test that waits this long has found a frame that waits for the host.
const STUCK: Duration = Duration::from_secs(20);

impl Held {
    pub fn start(answer: impl Fn(Action) -> Option<Reply> + Send + Sync + 'static) -> Self {
        let holding = Holding {
            on: true,
            asked: Vec::new(),
        };
        let state = Arc::new((Mutex::new(holding), Condvar::new()));
        let kept = Arc::clone(&state);
        let host = MadeUpHost::start(move |_, action| {
            let (state, changed) = &*kept;
            let mut state = state.lock().unwrap();
            let mut name = format!("{action:?}");
            name.truncate(name.find([' ', '(']).unwrap_or(name.len()));
            state.asked.push(name);
            let held = changed.wait_timeout_while(state, STUCK, |state| state.on);
            let (state, waited) = held.unwrap();
            drop(state);
            assert!(!waited.timed_out(), "a frame waited for the host");
            answer(action)
        });
        Self { host, state }
    }

    pub fn endpoint(&self) -> &std::path::Path {
        &self.host.endpoint
    }

    /// Holds the answers from now on, or lets them go.
    pub fn hold(&self, on: bool) {
        self.state.0.lock().unwrap().on = on;
        self.state.1.notify_all();
    }

    pub fn asked(&self) -> Vec<String> {
        self.state.0.lock().unwrap().asked.clone()
    }

    /// The connection of a window. Without the window its requests would run
    /// in the frame.
    pub fn client(&self) -> (Client, Window) {
        let client = Client::connect(&self.host.endpoint).unwrap();
        let mut window = Window::default();
        window.prepare(&Context::default(), &client);
        (client, window)
    }

    /// Runs frames until something is there.
    pub fn until<T>(mut frame: impl FnMut() -> Option<T>) -> T {
        let started = Instant::now();
        loop {
            if let Some(found) = frame() {
                return found;
            }
            assert!(started.elapsed() < STUCK, "nothing came");
            thread::sleep(Duration::from_millis(2));
        }
    }
}

fn info() -> Reply {
    serde_json::from_value(serde_json::json!({
        "result": "host_info",
        "data": {
            "revision": "made up", "protocol": togle_session::VERSION, "store": 1,
            "staged": false, "agent_states": true, "chat_quotes": true,
            "geni_setup": 1, "inbox_handling": true, "inbox_discussion": true,
        },
    }))
    .unwrap()
}
