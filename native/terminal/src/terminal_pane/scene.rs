//! Terminals of a real host in a window without a screen. The host and its
//! programs are this test program again, each in a process of its own with a
//! made-up home. The programs draw like Codex and like Claude Code.
mod storm;

use super::{Pane, PaneView};
use crate::made_up_cli::{Cli, Felt, PASTE};
use eframe::egui::{Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect, pos2, vec2};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_session::{Action, Reply, Session};

/// On a computer without other work, a key is at its program in 10 ms.
const LATE: Duration = Duration::from_millis(500);
const HOST: &str = "terminal_pane::scene::the_host_of_a_scene";
const CODEX: &str = "terminal_pane::scene::a_program_like_codex";
const CLAUDE: &str = "terminal_pane::scene::a_program_like_claude";

#[test]
#[ignore = "a scene starts it"]
fn the_host_of_a_scene() {
    let path = std::env::var_os("TOGLE_SCENE").expect("a scene");
    togle_native_host::serve(Path::new(&path)).unwrap();
}

#[test]
#[ignore = "a scene starts it"]
fn a_program_like_codex() {
    run_cli(true);
}

#[test]
#[ignore = "a scene starts it"]
fn a_program_like_claude() {
    run_cli(false);
}

/// The keys come as they are, without an echo of the console.
#[cfg(windows)]
fn take_the_keyboard() {
    use windows_sys::Win32::System::Console::*;
    // SAFETY: Both handles belong to this process for its whole life.
    unsafe {
        let keys = GetStdHandle(STD_INPUT_HANDLE);
        assert_ne!(SetConsoleMode(keys, ENABLE_VIRTUAL_TERMINAL_INPUT), 0);
        let screen = GetStdHandle(STD_OUTPUT_HANDLE);
        let draws = ENABLE_PROCESSED_OUTPUT
            | ENABLE_WRAP_AT_EOL_OUTPUT
            | ENABLE_VIRTUAL_TERMINAL_PROCESSING
            | DISABLE_NEWLINE_AUTO_RETURN;
        assert_ne!(SetConsoleMode(screen, draws), 0);
        SetConsoleCP(65001);
        SetConsoleOutputCP(65001);
    }
}

#[cfg(unix)]
fn take_the_keyboard() {
    let set = Command::new("stty").args(["raw", "-echo"]).status();
    assert!(set.unwrap().success());
}

/// It writes down every byte that it gets. A file `lines` in its folder makes
/// it write a line each so many milliseconds.
fn run_cli(codex: bool) {
    assert!(std::env::var_os("TOGLE_SCENE").is_some(), "not in a scene");
    let folder = std::env::current_dir().unwrap();
    take_the_keyboard();
    let (tell, keys) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = [0; 4096];
        while let Ok(count @ 1..) = std::io::stdin().lock().read(&mut bytes) {
            if tell.send((bytes[..count].to_vec(), now())).is_err() {
                break;
            }
        }
        std::process::exit(0);
    });
    let mut got = std::fs::File::create(folder.join("got")).unwrap();
    let mut times = std::fs::File::create(folder.join("came")).unwrap();
    let mut cli = Cli::new(codex, 0);
    let draw = |cli: &mut Cli, new: &[String], whole: bool| {
        let mut out = std::io::stdout().lock();
        out.write_all(cli.draw(new, whole).as_bytes()).unwrap();
        out.flush().unwrap();
    };
    out(b"\x1b[2J\x1b[3J\x1b[H\x1b[?2004h");
    let first: Vec<_> = (0..200).map(|line| format!("line {line}.")).collect();
    draw(&mut cli, &first, true);
    let (mut lines, mut wrote) = (first.len(), Instant::now());
    let mut looked = Instant::now();
    let mut every = None;
    loop {
        if looked.elapsed() > Duration::from_millis(50) {
            looked = Instant::now();
            let text = std::fs::read_to_string(folder.join("lines")).ok();
            every = text.and_then(|text| text.trim().parse().ok());
        }
        if let Some(every) = every
            && wrote.elapsed() >= Duration::from_millis(every)
        {
            wrote = Instant::now();
            draw(&mut cli, &[format!("line {lines}.")], true);
            lines += 1;
        }
        let Ok((bytes, came)) = keys.recv_timeout(Duration::from_millis(10)) else {
            continue;
        };
        writeln!(times, "{came} {}", bytes.len()).unwrap();
        got.write_all(&bytes).unwrap();
        got.flush().unwrap();
        let sent = cli.lines.len();
        cli.take(&String::from_utf8_lossy(&bytes));
        let new = cli.lines.split_off(sent);
        if codex {
            draw(&mut cli, &new, false);
            std::thread::sleep(Duration::from_millis(9));
            draw(&mut cli, &[], true);
        } else {
            draw(&mut cli, &new, true);
        }
    }
}

/// The same clock for every program, in microseconds.
fn now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.unwrap().as_micros() as u64
}

fn out(bytes: &[u8]) {
    let mut out = std::io::stdout().lock();
    out.write_all(bytes).unwrap();
    out.flush().unwrap();
}

/// A program and what the window knows of it.
struct Program {
    folder: PathBuf,
    session: Session,
    pane: Pane,
}

struct Scene {
    ctx: eframe::egui::Context,
    began: Instant,
    size: eframe::egui::Vec2,
    scale: f32,
    focused: bool,
    programs: Vec<Program>,
    client: Client,
    painted: Vec<(String, Rect)>,
    copied: Option<String>,
    slowest: Duration,
    endpoint: PathBuf,
    host: Child,
    _root: tempfile::TempDir,
}

impl Drop for Scene {
    fn drop(&mut self) {
        for program in &self.programs {
            let session = program.session.id;
            let _ = self.client.call(Action::Stop { session });
        }
        let _ = self.client.call(Action::Shutdown);
        let late = Instant::now() + Duration::from_secs(5);
        while matches!(self.host.try_wait(), Ok(None)) && Instant::now() < late {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.host.kill();
        let _ = self.host.wait();
    }
}

fn this_program() -> PathBuf {
    std::env::current_exe().unwrap()
}

impl Scene {
    fn open(programs: &[&str]) -> Option<Self> {
        let library: PathBuf = std::env::var_os("TOGLE_GHOSTTY_VT")?.into();
        let root = tempfile::tempdir().unwrap();
        #[cfg(windows)]
        let endpoint: PathBuf = {
            use std::sync::atomic::{AtomicU32, Ordering};
            static SCENES: AtomicU32 = AtomicU32::new(0);
            let scene = SCENES.fetch_add(1, Ordering::Relaxed);
            format!("togle-scene-{}-{scene}", std::process::id()).into()
        };
        #[cfg(unix)]
        let endpoint = root.path().join("ipc/host.sock");
        let mut host = Command::new(this_program());
        host.args(["--exact", HOST, "--ignored", "--nocapture"])
            .current_dir(root.path())
            .env("TOGLE_SCENE", &endpoint)
            .env("TOGLE_NATIVE_DEV_DATA", root.path().join("data"))
            .env("TOGLE_NATIVE_DEV_SOCKET", &endpoint)
            .env("TOGLE_NATIVE_FIND_AGENTS", "0")
            .env("TOGLE_NATIVE_SHARE_ALL", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for home in ["HOME", "USERPROFILE", "CODEX_HOME", "CLAUDE_CONFIG_DIR"] {
            let folder = root.path().join("home");
            std::fs::create_dir_all(&folder).unwrap();
            host.env(home, folder);
        }
        let host = host.spawn().unwrap();
        let late = Instant::now() + Duration::from_secs(30);
        let client = loop {
            match Client::connect(&endpoint) {
                Ok(client) => break client,
                Err(error) if Instant::now() > late => panic!("no host: {error}"),
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        let ctx = eframe::egui::Context::default();
        // The scenes of a test change the size of the letters. That stays here.
        togle_native_terminal::theme::apply_desktop_style(&ctx);
        ctx.set_theme(eframe::egui::Theme::Dark);
        let mut scene = Self {
            ctx,
            began: Instant::now(),
            size: vec2(1000., 560.),
            scale: 1.,
            focused: true,
            programs: Vec::new(),
            client,
            painted: Vec::new(),
            copied: None,
            slowest: Duration::ZERO,
            endpoint,
            host,
            _root: root,
        };
        for (number, test) in programs.iter().enumerate() {
            let folder = scene._root.path().join(format!("project {number}"));
            std::fs::create_dir(&folder).unwrap();
            let folder = folder.canonicalize().unwrap();
            let words = ["--exact", test, "--ignored", "--nocapture"];
            let start = Action::Start {
                program: this_program(),
                args: words.map(str::to_owned).into(),
                folder: folder.clone(),
            };
            let session = match scene.client.call(start).unwrap() {
                Reply::Started(session) => session,
                reply => panic!("{reply:?}"),
            };
            let pane = Pane::attach(&library, &scene.endpoint, &session).unwrap();
            scene.programs.push(Program {
                folder,
                session,
                pane,
            });
        }
        for number in 0..programs.len() {
            scene.until("the first screen", |scene| {
                scene.rows(number).iter().any(|row| row == "ready")
            });
        }
        scene.rest(Duration::from_millis(400));
        scene.click(pos2(200., 200.));
        Some(scene)
    }

    fn frame(&mut self, events: Vec<Event>) {
        let output = self.pass(events);
        let words = output.shapes.iter().filter_map(|shape| match &shape.shape {
            eframe::egui::Shape::Text(text) => {
                Some((text.galley.text().to_owned(), text.visual_bounding_rect()))
            }
            _ => None,
        });
        self.painted = words.collect();
        for command in output.platform_output.commands {
            if let eframe::egui::OutputCommand::CopyText(words) = command {
                self.copied = Some(words);
            }
        }
    }

    /// One frame of the window, and what it draws.
    fn pass(&mut self, events: Vec<Event>) -> eframe::egui::FullOutput {
        let screen = Rect::from_min_size(Pos2::ZERO, self.size);
        let window = eframe::egui::ViewportInfo {
            native_pixels_per_point: Some(self.scale),
            ..Default::default()
        };
        let input = eframe::egui::RawInput {
            viewports: [(eframe::egui::ViewportId::ROOT, window)]
                .into_iter()
                .collect(),
            screen_rect: Some(screen),
            time: Some(self.began.elapsed().as_secs_f64()),
            focused: self.focused,
            events,
            ..Default::default()
        };
        let at = Instant::now();
        let output = self.ctx.clone().run(input, |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                let all = ui.available_rect_before_wrap();
                let width = all.width() / self.programs.len() as f32;
                for (index, program) in self.programs.iter_mut().enumerate() {
                    let from = all.min + vec2(width * index as f32, 0.);
                    let room = Rect::from_min_size(from, vec2(width - 8., all.height()));
                    let view = PaneView {
                        question_height: 0.,
                        master_title: None,
                        mark: None,
                        alone: false,
                        index,
                        active: true,
                        focus: false,
                        zoom: None,
                        controls: None,
                        vacancy: None,
                    };
                    program.pane.refresh(ctx);
                    program.pane.show(ui, room, Some(view));
                }
            });
        });
        self.slowest = self.slowest.max(at.elapsed());
        std::thread::sleep(Duration::from_millis(3));
        output
    }

    fn rest(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.frame(Vec::new());
        }
    }

    fn until(&mut self, what: &str, there: impl Fn(&Self) -> bool) {
        let began = Instant::now();
        while !there(self) {
            self.frame(Vec::new());
            if began.elapsed() > Duration::from_secs(15) {
                let screens: Vec<_> = (0..self.programs.len()).map(|n| self.rows(n)).collect();
                let got: Vec<_> = (0..self.programs.len()).map(|n| self.got(n)).collect();
                panic!("{what}: {screens:#?} {got:?} {:#?}", self.painted);
            }
        }
    }

    /// The first line once the view rests, also when other work slows down
    /// this computer.
    fn still(&mut self) -> String {
        let began = Instant::now();
        let (mut top, mut since) = (self.rows(0)[0].clone(), began);
        // The host can take a while to answer the last turn of the wheel.
        while since.elapsed() < Duration::from_millis(1_000) {
            self.frame(Vec::new());
            let now = &self.rows(0)[0];
            if *now != top {
                (top, since) = (now.clone(), Instant::now());
            }
            assert!(began.elapsed() < Duration::from_secs(15), "it never rests");
        }
        top
    }

    fn pointer(&mut self, pos: Pos2, pressed: bool) {
        let button = Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos), button]);
    }

    fn click(&mut self, pos: Pos2) {
        self.pointer(pos, true);
        self.pointer(pos, false);
    }

    fn wheel(&mut self, lines: f32) {
        self.frame(vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0., lines),
            modifiers: Modifiers::NONE,
        }]);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
    }

    fn write(&mut self, words: &str) {
        for letter in words.chars() {
            self.frame(vec![Event::Text(letter.to_string())]);
        }
    }

    fn rows(&self, program: usize) -> Vec<String> {
        let frame = self.programs[program].pane.screen.frame.as_ref();
        let rows = frame.into_iter().flat_map(|frame| &frame.rows).map(|row| {
            let row: String = row.iter().map(|cell| cell.text.as_str()).collect();
            row.trim_end().to_owned()
        });
        rows.collect()
    }

    fn place(&self, words: &str) -> Rect {
        let found = self.painted.iter().find(|(text, _)| text.contains(words));
        found
            .unwrap_or_else(|| panic!("{words}: {:#?}", self.painted))
            .1
    }

    fn got(&self, program: usize) -> String {
        let bytes = std::fs::read(self.programs[program].folder.join("got"));
        String::from_utf8_lossy(&bytes.unwrap_or_default()).into_owned()
    }

    /// When the program got each byte.
    fn came(&self, program: usize) -> Vec<Instant> {
        let file = self.programs[program].folder.join("came");
        let text = std::fs::read_to_string(file).unwrap();
        let (here, clock) = (Instant::now(), now());
        let rows = text.lines().flat_map(|row| {
            let (at, bytes) = row.split_once(' ').unwrap();
            let ago = clock.saturating_sub(at.parse().unwrap());
            let at = here - Duration::from_micros(ago);
            std::iter::repeat_n(at, bytes.parse().unwrap())
        });
        rows.collect()
    }

    /// The program writes a line this often, or none.
    fn lines(&self, program: usize, every: Option<u64>) {
        let file = self.programs[program].folder.join("lines");
        let text = every.map_or_else(|| "-".to_owned(), |every| every.to_string());
        std::fs::write(file, text).unwrap();
    }

    fn position(&self) -> u32 {
        self.programs[0]
            .pane
            .live
            .as_ref()
            .map_or(0, |live| live.history_rows)
    }
}

/// The made-up Codex draws for 15 ms after each key, so the test looks at the
/// time when a key came and not at the time when the program is done with it.
#[test]
fn keys_after_a_long_idle_arrive_at_once_and_in_order() {
    for program in [CODEX, CLAUDE] {
        let Some(mut scene) = Scene::open(&[program]) else {
            return;
        };
        let felt = Felt::start();
        let (mut typed, mut pressed) = (String::new(), Vec::new());
        for words in ["fix the", " tset\x7f\x7f\x7fest", " again"] {
            scene.rest(Duration::from_millis(2_500));
            scene.slowest = Duration::ZERO;
            for letter in words.chars() {
                pressed.push(Instant::now());
                match letter {
                    '\x7f' => scene.key(Key::Backspace, Modifiers::NONE),
                    letter => scene.write(&letter.to_string()),
                }
            }
            typed.push_str(words);
            // When the host had the last key.
            let mut host = None;
            let began = Instant::now();
            while scene.got(0) != typed {
                let live = scene.programs[0].pane.live.as_ref().unwrap();
                if !live.sending() {
                    host.get_or_insert_with(Instant::now);
                }
                assert!(
                    began.elapsed() < Duration::from_secs(60),
                    "{typed:?} never came"
                );
                scene.frame(Vec::new());
            }
            let (here, host) = (Instant::now(), host.unwrap_or(began));
            let came = scene.came(0);
            assert_eq!(came.len(), pressed.len());
            let from = pressed.len() - words.len();
            let ways = pressed.iter().zip(&came).skip(from);
            let (waited, at) = ways
                .map(|(from, to)| (felt.between(*from, *to), to.duration_since(*from)))
                .max()
                .unwrap();
            let last = *pressed.last().unwrap();
            let after = |at: Instant| (at.duration_since(last), felt.between(last, at));
            let told = format!(
                "The slowest key took {at:?} to the program, and {waited:?} of that without the \
                 other work of this computer. After the last key, the host had it in {:?} and \
                 the program was done with it in {:?}. The longest frame took {:?}.",
                after(host),
                after(here),
                scene.slowest
            );
            println!("{told}");
            assert!(waited < LATE, "{told}");
        }
        let mark = if program == CODEX { '›' } else { '❯' };
        let prompt = format!("{mark} fix the test again");
        scene.until("the prompt", |scene| scene.rows(0).contains(&prompt));
    }
}

/// Another window can hold the keys. This one takes them once they are free,
/// and never sends what was refused.
#[test]
fn a_refused_key_is_told_and_never_comes_later() {
    let Some(mut scene) = Scene::open(&[CODEX]) else {
        return;
    };
    let session = scene.programs[0].session.id;
    let mut other = Client::connect(&scene.endpoint).unwrap();
    let mut taken = false;
    let late = Instant::now() + Duration::from_secs(20);
    while !taken && Instant::now() < late {
        // This window gives them back after it was idle.
        taken = matches!(
            other.call(Action::Acquire { session }),
            Ok(Reply::Acquired { .. })
        );
        scene.rest(Duration::from_millis(50));
    }
    assert!(taken, "the keys never got free");
    scene.write("x");
    scene.until("the reason", |scene| {
        let mut words = scene.painted.iter();
        words.any(|(text, _)| text.contains("typing here"))
    });
    other.call(Action::Release { session }).unwrap();
    scene.rest(Duration::from_millis(200));
    scene.write("yes");
    scene.until("the next keys", |scene| scene.got(0) == "yes");
    scene.rest(Duration::from_millis(300));
    assert_eq!(scene.got(0), "yes");
}

#[test]
fn the_wheel_and_the_keys_go_back_and_to_the_end_while_lines_come() {
    for program in [CODEX, CLAUDE] {
        let Some(mut scene) = Scene::open(&[program]) else {
            return;
        };
        scene.lines(0, Some(30));
        scene.rest(Duration::from_millis(400));
        for _ in 0..6 {
            scene.wheel(2.);
        }
        scene.until("older lines", |scene| scene.position() > 0);
        let top = scene.still();
        assert!(top.starts_with("line "), "{top}");
        // The lines that someone reads stay where they are.
        for _ in 0..80 {
            scene.frame(Vec::new());
            assert_eq!(scene.rows(0)[0], top);
        }
        let back = scene.position();
        scene.key(Key::PageUp, Modifiers::SHIFT);
        scene.until("a page up", |scene| {
            scene.position() > back && scene.rows(0)[0] != top
        });
        for by_keys in [false, true] {
            if by_keys {
                scene.wheel(4.);
                scene.until("older lines", |scene| scene.position() > 0);
                scene.key(Key::End, Modifiers::CTRL | Modifiers::SHIFT);
            } else {
                for _ in 0..200 {
                    scene.wheel(-4.);
                }
            }
            scene.until("the end", |scene| {
                scene.position() == 0 && scene.rows(0).iter().any(|row| row == "ready")
            });
            // It goes on with the newest lines.
            let now = scene.rows(0)[0].clone();
            scene.until("newer lines", |scene| scene.rows(0)[0] != now);
        }
        scene.write("typed");
        scene.until("all keys", |scene| scene.got(0) == "typed");
    }
}

#[test]
fn a_focused_terminal_accepts_keys_after_repeated_losses_without_a_click() {
    let Some(mut scene) = Scene::open(&[CODEX]) else {
        return;
    };
    scene.write("one");
    scene.until("the first keys", |scene| scene.got(0) == "one");
    // The plain Disconnected banner used to wait here for a click.
    scene.programs[0].pane.follow_failed = true;
    scene.until("automatic reconnect", |scene| scene.programs[0].pane.runs());
    for (error, keys, expected) in [
        (
            std::io::Error::from(std::io::ErrorKind::ConnectionReset).into(),
            "two",
            "onetwo",
        ),
        (
            anyhow::anyhow!("Togle is checking an update. Try again in a moment."),
            "three",
            "onetwothree",
        ),
    ] {
        scene.programs[0].pane.lost(error, false);
        scene.until("the same terminal", |scene| scene.programs[0].pane.runs());
        scene.write(keys);
        scene.until("keys without another click", |scene| {
            scene.got(0) == expected
        });
    }
}

/// Someone presses a button over the terminal and types on.
#[test]
fn a_button_over_a_terminal_gives_the_keyboard_back() {
    let Some(mut scene) = Scene::open(&[CODEX]) else {
        return;
    };
    for _ in 0..6 {
        scene.wheel(2.);
    }
    scene.until("older lines", |scene| scene.position() > 0);
    scene.still();
    let button = scene.place("Jump to latest").center();
    scene.click(button);
    scene.write("one");
    scene.until("the keys after the way back", |scene| scene.got(0) == "one");

    let pane = &mut scene.programs[0].pane;
    pane.follow_failed = true;
    pane.message = Some("Unknown session".into());
    scene.frame(Vec::new());
    let button = scene.place("Reconnect").center();
    scene.click(button);
    // The host still has to notice that the old connection ended.
    scene.rest(Duration::from_millis(400));
    scene.write("two");
    scene.until("the keys after the new connection", |scene| {
        scene.got(0) == "onetwo"
    });
}

#[test]
fn a_selection_stays_on_its_words_while_lines_come() {
    let Some(mut scene) = Scene::open(&[CODEX]) else {
        return;
    };
    // The first screen can come in parts. On a busy computer it also comes
    // before the window has its size, and then empty rows stay below it.
    let last = |scene: &Scene| {
        let rows = scene.rows(0);
        rows.iter().rposition(|row| row.starts_with("line "))
    };
    scene.until("the first lines", |scene| {
        last(scene).is_some_and(|row| row > 4)
    });
    // A line further up, so that new ones move it.
    let row = last(&scene).unwrap() - 4;
    let words = scene.rows(0)[row].clone();
    let (left, right) = {
        let row = scene.place(&words);
        (row.left_center(), row.right_center())
    };
    scene.pointer(left + vec2(1., 0.), true);
    for step in 1..=5 {
        let to = left.lerp(right + vec2(60., 0.), step as f32 / 5.);
        scene.frame(vec![Event::PointerMoved(to)]);
    }
    scene.pointer(right + vec2(60., 0.), false);
    scene.lines(0, Some(80));
    scene.until("more lines", |scene| scene.rows(0)[row] != words);
    scene.lines(0, None);
    scene.rest(Duration::from_millis(200));
    scene.frame(vec![Event::Copy]);
    assert_eq!(scene.copied.as_deref().map(str::trim), Some(words.as_str()));
    assert_eq!(scene.got(0), "");
}

#[test]
fn a_paste_of_several_lines_arrives_once_and_whole() {
    for program in [CODEX, CLAUDE] {
        let Some(mut scene) = Scene::open(&[program]) else {
            return;
        };
        let long = "one line of many\n".repeat(2_600);
        scene.write("a");
        scene.frame(vec![Event::Paste("one\ntwo\nthree".into())]);
        scene.write("b");
        scene.frame(vec![Event::Paste(long.clone())]);
        scene.write("c");
        let all = "a[one\ntwo\nthree]b[".to_owned() + &long + "]c";
        let same = move |got: String| {
            let got = got.replace(PASTE.0, "[").replace(PASTE.1, "]");
            got.replace('\r', "\n") == all
        };
        scene.until("both pastes", |scene| same(scene.got(0)));
        scene.rest(Duration::from_millis(300));
        assert!(same(scene.got(0)));
    }
}

#[test]
fn a_new_size_while_someone_types_loses_no_key() {
    for program in [CODEX, CLAUDE] {
        let Some(mut scene) = Scene::open(&[program]) else {
            return;
        };
        let words = "the window grows while i write this";
        for (step, letter) in words.chars().enumerate() {
            scene.size = vec2(700. + 11. * step as f32, 420. + 6. * step as f32);
            scene.write(&letter.to_string());
        }
        scene.until("all keys", |scene| scene.got(0) == words);
        scene.until("the last size", |scene| {
            let live = scene.programs[0].pane.live.as_ref().unwrap();
            let rows = scene.rows(0).len();
            live.grid.is_some_and(|(_, grid)| usize::from(grid) == rows)
        });
        let mark = if program == CODEX { '›' } else { '❯' };
        let prompt = format!("{mark} {words}");
        scene.until("the prompt", |scene| scene.rows(0).contains(&prompt));
    }
}

#[test]
fn each_terminal_gets_its_own_keys_also_after_another_window() {
    let Some(mut scene) = Scene::open(&[CODEX, CLAUDE]) else {
        return;
    };
    let places = [scene.place("›"), scene.place("❯")].map(|row| row.center());
    let mut all = [String::new(), String::new()];
    for round in 0..8 {
        let terminal = round % 2;
        scene.click(places[terminal]);
        let words = format!("round {round} ");
        scene.write(&words);
        all[terminal] += &words;
        if round > 3 {
            // Another window is in front for a moment.
            scene.focused = false;
            scene.frame(vec![Event::WindowFocused(false)]);
            scene.rest(Duration::from_millis(200));
            scene.focused = true;
            scene.frame(vec![Event::WindowFocused(true)]);
            scene.write("back ");
            all[terminal] += "back ";
        }
    }
    scene.until("all keys", |scene| [scene.got(0), scene.got(1)] == all);
}

#[cfg(windows)]
fn processor_time(process: windows_sys::Win32::Foundation::HANDLE) -> Duration {
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetProcessTimes};
    let mut times = [FILETIME::default(); 4];
    let [made, ended, kernel, user] = &mut times;
    // SAFETY: The handle is open and every pointer is valid during the call.
    let read = unsafe { GetProcessTimes(process, made, ended, kernel, user) };
    assert_ne!(read, 0);
    let ticks =
        |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    Duration::from_nanos((ticks(times[2]) + ticks(times[3])) * 100)
}

/// Prints what three programs that write a line every 12 ms cost, with 60
/// frames a second and someone who types. Run it with `--release`.
#[cfg(windows)]
#[test]
#[ignore = "it measures"]
fn three_busy_terminals_in_numbers() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut scene = Scene::open(&[CLAUDE, CODEX, CLAUDE]).expect("the terminal library");
    scene.size = vec2(1800., 1000.);
    for program in 0..3 {
        scene.lines(program, Some(12));
    }
    scene.click(pos2(200., 200.));
    scene.rest(Duration::from_secs(2));
    // SAFETY: This handle is always valid.
    let window = || processor_time(unsafe { GetCurrentProcess() });
    let host = |scene: &Scene| processor_time(scene.host.as_raw_handle());
    let before = (window(), host(&scene), Instant::now());
    let (mut frames, mut keys, mut words) = (Vec::new(), Vec::new(), String::new());
    let mut waits: Option<Instant> = None;
    for frame in 0..1200_u32 {
        let next = Instant::now() + Duration::from_micros(16_667);
        let mut events = Vec::new();
        if waits.is_none() && frame.is_multiple_of(8) && keys.len() < 100 {
            let letter = char::from(b'a' + (keys.len() % 26) as u8);
            words.push(letter);
            events.push(Event::Text(letter.to_string()));
            waits = Some(Instant::now());
        }
        scene.slowest = Duration::ZERO;
        scene.frame(events);
        frames.push(scene.slowest);
        let tail = &words[words.len().saturating_sub(20)..];
        if let Some(since) = waits
            && scene.painted.iter().any(|(text, _)| text.contains(tail))
        {
            keys.push(since.elapsed());
            waits = None;
        }
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    let all = before.2.elapsed().as_secs_f64();
    let share = |now: Duration, then: Duration| 100. * (now - then).as_secs_f64() / all;
    let told = |name: &str, mut times: Vec<Duration>| {
        times.sort();
        let at = |part: f64| times[(times.len() as f64 * part) as usize].as_secs_f64() * 1e3;
        let last = times.last().unwrap().as_secs_f64() * 1e3;
        let count = times.len();
        println!(
            "{name}: {:.2} / {:.2} / {last:.2} ms ({count})",
            at(0.5),
            at(0.95)
        );
    };
    println!("Median / 95 % / longest");
    told("frame", frames);
    told("letter until it shows", keys);
    println!(
        "Of one core: window {:.1} %, host {:.1} %",
        share(window(), before.0),
        share(host(&scene), before.1)
    );
}
