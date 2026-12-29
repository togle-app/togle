//! Someone opens an agent or a shell of this computer and types on at once.
//! A made-up host has the programs.
use super::*;
use crate::{
    enter::{First, UNSENT},
    made_up_host::{Held, MadeUpHost, codex_box, drawn},
};
use eframe::egui::{
    CentralPanel, Context, Event, Key, Modifiers, RawInput, Rect, Shape, pos2, vec2,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Instant,
};
use togle_session::{Action, Frame, Reply, Screen};

const AGENT: u64 = 5;
const OTHER: u64 = 6;
const SHELL: u64 = 9;

#[derive(Default)]
struct Programs {
    sessions: Vec<Session>,
    stopped: Option<&'static str>,
    /// The screen of each, with its number. One without a screen starts.
    screens: BTreeMap<u64, (u64, Frame)>,
    /// What each of them got.
    got: BTreeMap<u64, String>,
}

impl Programs {
    fn answer(&mut self, action: Action) -> Reply {
        match action {
            Action::List => Reply::Sessions(self.sessions.clone()),
            Action::CodexChat { session: AGENT } if self.stopped.is_some() => Reply::Chat(
                serde_json::from_value(serde_json::json!({
                    "ready":false,"working":false,"disconnected":true,
                    "can_resume":self.sessions[0].can_resume,"notice":self.stopped,
                    "messages":[],"pending":[],"queued":[],"draft":{"text":"","version":0}
                }))
                .unwrap(),
            ),
            Action::ResumeCli { session: AGENT } if self.sessions[0].can_resume => {
                let row = &mut self.sessions[0];
                assert_eq!(row.id, AGENT);
                assert!(row.ended);
                row.ended = false;
                row.can_resume = false;
                row.pid = 140;
                Reply::Started(row.clone())
            }
            Action::Screen {
                session, revision, ..
            } => match self.screens.get(&session) {
                None => Reply::Error("Ghostty renderer is busy".into()),
                Some((number, frame)) => Reply::Screen(Screen {
                    revision: *number,
                    frame: (revision != Some(*number)).then(|| frame.clone()),
                    exit_code: None,
                    history_rows: 0,
                    kept: None,
                    view: None,
                }),
            },
            Action::Acquire { .. } | Action::AttachAgent { .. } => {
                Reply::Acquired { next_input: 1 }
            }
            Action::Input { session, bytes, .. } => {
                let got = self.got.entry(session).or_default();
                got.push_str(&String::from_utf8_lossy(&bytes));
                Reply::Queued
            }
            Action::Resize { .. } | Action::ClearGrid { .. } | Action::Release { .. } => Reply::Ok,
            _ => Reply::Error("The made-up host has only programs.".into()),
        }
    }
}

/// The window with one agent or shell in front.
struct Office {
    ctx: Context,
    desk: Desk,
    programs: Arc<Mutex<Programs>>,
    began: Instant,
    /// So many seconds went by at once.
    later: f64,
    /// All words in the last frame.
    words: String,
    _host: MadeUpHost,
}

impl Office {
    /// Someone just chose this one. None on a computer without the library.
    fn open(session: u64) -> Option<Self> {
        let library: PathBuf = std::env::var_os("TOGLE_GHOSTTY_VT")?.into();
        let sessions = serde_json::json!([
            {"id": AGENT, "pid": 120, "folder": "project",
                "cli": {"provider": "codex", "id": "work", "name": "Work"}},
            {"id": OTHER, "pid": 121, "folder": "project",
                "cli": {"provider": "codex", "id": "other", "name": "Other"}},
            {"id": SHELL, "pid": 122, "folder": "project", "parent": AGENT},
        ]);
        let programs = Arc::new(Mutex::new(Programs {
            sessions: serde_json::from_value(sessions).unwrap(),
            ..Programs::default()
        }));
        let kept = Arc::clone(&programs);
        let host = MadeUpHost::start(move |_, action| Some(kept.lock().unwrap().answer(action)));
        let ctx = Context::default();
        theme::apply_desktop(&ctx);
        let mut office = Self {
            desk: Desk::new(library, host.endpoint.clone()),
            ctx,
            programs,
            began: Instant::now(),
            later: 0.,
            words: String::new(),
            _host: host,
        };
        if session == SHELL {
            office.shows(AGENT, codex_box());
        }
        office.goes_to(session);
        Some(office)
    }

    fn sessions(&self) -> Vec<Session> {
        self.programs.lock().unwrap().sessions.clone()
    }

    fn goes_to(&mut self, session: u64) {
        let sessions = self.sessions();
        let window = self.desk.open(&sessions, session).unwrap();
        window.enter(&self.ctx, false);
        self.frame(Vec::new());
    }

    /// The program draws this from now on.
    fn shows(&self, session: u64, frame: Frame) {
        let screens = &mut self.programs.lock().unwrap().screens;
        let number = screens.get(&session).map_or(0, |(number, _)| *number);
        screens.insert(session, (number + 1, frame));
    }

    fn got(&self, session: u64) -> String {
        let got = &self.programs.lock().unwrap().got;
        got.get(&session).cloned().unwrap_or_default()
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.desk.next_frame(&self.ctx);
        let input = RawInput {
            time: Some(self.began.elapsed().as_secs_f64() + self.later),
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1200., 800.))),
            events,
            ..RawInput::default()
        };
        let output = self.ctx.clone().run(input, |ctx| {
            let window = self.desk.draw(ctx).unwrap();
            CentralPanel::default().show(ctx, |ui| window.page(ui));
        });
        let words = output.shapes.iter().filter_map(|shape| match &shape.shape {
            Shape::Text(text) => Some(text.galley.text().to_owned()),
            _ => None,
        });
        self.words = words.collect::<Vec<_>>().join("\n");
    }

    fn types(&mut self, words: &str) {
        for letter in words.chars() {
            self.frame(vec![Event::Text(letter.into())]);
        }
    }

    fn enters(&mut self) {
        let key = |pressed| Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![key(true), key(false)]);
    }

    /// Draws until the program got exactly this.
    fn gets(&mut self, session: u64, words: &str) {
        Held::until(|| {
            self.frame(Vec::new());
            (self.got(session) == words).then_some(())
        });
        self.rests();
        assert_eq!(self.got(session), words);
    }

    /// Draws until the terminal says that the words went nowhere.
    fn refuses(&mut self) {
        Held::until(|| {
            self.frame(Vec::new());
            self.words.contains(UNSENT).then_some(())
        });
        self.rests();
    }

    /// Something that comes late would show by then.
    fn rests(&mut self) {
        let until = Instant::now() + std::time::Duration::from_millis(200);
        while Instant::now() < until {
            self.frame(Vec::new());
        }
    }

    fn window(&mut self) -> &mut Window {
        self.desk.window().unwrap()
    }
}

#[test]
fn an_agent_gets_early_words_only_in_its_box() {
    let Some(mut office) = Office::open(AGENT) else {
        return;
    };
    office.types("hi");
    assert!(office.words.contains("2 letters wait."));
    office.shows(AGENT, codex_box());
    office.gets(AGENT, "hi");

    // It asks something that nobody has seen.
    let mut office = Office::open(AGENT).unwrap();
    office.types("2 menus");
    office.shows(AGENT, drawn(&["Which model?", "  1. Large", "› 2. Small|"]));
    office.refuses();
    office.types(" 1");
    office.enters();
    assert_eq!(office.got(AGENT), "");
    office.types("1");
    office.gets(AGENT, "1");

    // It has no prompt yet, and can still ask.
    let mut office = Office::open(AGENT).unwrap();
    office.types("hi");
    office.shows(AGENT, drawn(&["Loading the session|"]));
    Held::until(|| {
        office.frame(Vec::new());
        let first = office.window().pane(PaneId::Primary).unwrap().first();
        (first == First::Unclear).then_some(())
    });
    office.later += 5.;
    office.rests();
    assert_eq!(office.got(AGENT), "");
    assert!(office.words.contains("2 letters wait."));
    office.shows(AGENT, codex_box());
    office.gets(AGENT, "hi");
}

#[test]
fn a_shell_gets_early_words_unless_it_asks() {
    let Some(mut office) = Office::open(SHELL) else {
        return;
    };
    office.types("ls");
    office.shows(SHELL, drawn(&["$ |"]));
    office.gets(SHELL, "ls");
    assert_eq!(office.got(AGENT), "");

    let mut office = Office::open(SHELL).unwrap();
    office.types("ls");
    office.shows(SHELL, drawn(&["Password: |"]));
    office.refuses();
    assert_eq!(office.got(SHELL), "");
}

/// An editor or `less` can be in it by now.
#[test]
fn a_shell_that_opens_again_gets_early_words_only_in_the_same_row() {
    for (row, same) in [("$ |", true), ("menu.txt |", false)] {
        let Some(mut office) = Office::open(SHELL) else {
            return;
        };
        office.shows(SHELL, drawn(&["$ |"]));
        office.types("a");
        office.gets(SHELL, "a");
        // The connection ends, and someone comes back to it.
        office.programs.lock().unwrap().screens.remove(&SHELL);
        office.window().shells[0].reconnect();
        office.goes_to(SHELL);
        office.types("dd");
        office.rests();
        assert_eq!(office.window().active_pane, PaneId::Shell(SHELL));
        assert_eq!(office.got(AGENT), "");
        assert_eq!(office.got(SHELL), "a");
        office.shows(SHELL, drawn(&["", row]));
        if same {
            office.gets(SHELL, "add");
        } else {
            office.refuses();
            assert_eq!(office.got(SHELL), "a");
        }
        assert_eq!(office.got(AGENT), "");
    }
}

#[test]
fn a_replaced_shell_sends_no_early_words_to_the_agent_or_the_new_process() {
    let Some(mut office) = Office::open(SHELL) else {
        return;
    };
    office.shows(SHELL, drawn(&["$ |"]));
    office.types("a");
    office.gets(SHELL, "a");
    // The prompt looks identical, but its owner changed.
    {
        let mut host = office.programs.lock().unwrap();
        let shell = host
            .sessions
            .iter_mut()
            .find(|row| row.id == SHELL)
            .unwrap();
        shell.pid += 1;
    }
    office.window().shells[0].reconnect();
    office.goes_to(SHELL);
    office.types("dd");
    Held::until(|| {
        office.frame(Vec::new());
        office.window().shells[0].message.clone()
    });
    office.enters();
    office.rests();
    assert_eq!(office.got(AGENT), "");
    assert_eq!(office.got(SHELL), "a");
}

#[test]
fn words_for_an_agent_end_when_someone_opens_another_one() {
    let Some(mut office) = Office::open(AGENT) else {
        return;
    };
    office.types("hi");
    let waits = |window: &Window, ctx: &Context| window.wants_keys.waits(ctx);
    assert!(waits(office.desk.window().unwrap(), &office.ctx));
    office.desk.put_back();
    assert!(!waits(&office.desk.behind[0].1, &office.ctx));
    office.goes_to(OTHER);
    for session in [AGENT, OTHER] {
        office.shows(session, codex_box());
    }
    office.rests();
    office.goes_to(AGENT);
    office.rests();
    for session in [AGENT, OTHER] {
        assert_eq!(office.got(session), "");
    }
}

#[test]
fn stopped_task_shows_the_verified_thread_or_a_read_only_explanation() {
    for (verified, notice) in [
        (true, togle_session::CODEX_VERIFIED),
        (false, togle_session::CODEX_REVIEW),
    ] {
        let Some(mut office) = Office::open(OTHER) else {
            return;
        };
        {
            let mut host = office.programs.lock().unwrap();
            // The stopped session has no live shell after a host restart.
            host.sessions.retain(|row| row.id != SHELL);
            host.stopped = Some(notice);
            let row = &mut host.sessions[0];
            row.ended = true;
            row.pid = 0;
            row.can_resume = verified;
            row.queued_start = verified;
        }
        office.goes_to(AGENT);
        let ctx = office.ctx.clone();
        office.window().enter(&ctx, true);
        Held::until(|| {
            office.frame(Vec::new());
            assert!(office.began.elapsed().as_secs() < 10, "{}", office.words);
            office
                .words
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .contains(notice)
                .then_some(())
        });
        assert!(office.words.contains("Read the conversation"));
        assert_eq!(
            office.words.lines().any(|word| word == "Continue"),
            verified,
            "{}",
            office.words
        );
        assert!(office.sessions()[0].ended && office.got(AGENT).is_empty());
    }
}

#[test]
fn a_saved_conversation_replaces_reconnect_after_a_host_restart() {
    let Some(mut office) = Office::open(AGENT) else {
        return;
    };
    office.types("old");
    let mut rows = office.sessions();
    rows.retain(|row| row.id == AGENT);
    rows[0].ended = true;
    rows[0].pid = 0;
    rows[0].can_resume = true;
    rows[0].queued_start = true;

    // A list can arrive before the original connection fails.
    office.desk.follow(&rows);
    assert!(office.window().primary.runs());
    office.programs.lock().unwrap().sessions = rows.clone();
    office.window().primary.reconnect();
    Held::until(|| {
        office.frame(Vec::new());
        office.window().primary.message.clone()
    });
    assert!(office.window().primary.follow_failed);
    let mut other = rows.clone();
    other[0].cli.as_mut().unwrap().id = "other".into();
    office.desk.follow(&other);
    assert!(office.window().primary.follow_failed);

    office.desk.follow(&rows);
    assert!(office.window().primary.live.is_none());
    let ctx = office.ctx.clone();
    office.window().enter(&ctx, true);
    office.frame(Vec::new());
    assert!(office.words.contains("Continue"), "{}", office.words);
    assert!(office.words.contains("Read the conversation"));
    assert!(!office.words.contains("Reconnect"));
    assert!(office.got(AGENT).is_empty());

    // Archived history is still readable, even with a delayed Continue click.
    let mut groups = togle_session::AgentGroups::default();
    groups.archived.insert(AGENT);
    office.window().follow_archive(&groups);
    office.window().start(&ctx, crate::chat::Go::Here);
    office.frame(Vec::new());
    assert!(office.words.contains("Read the conversation"));
    assert!(office.words.contains("Restore this session"));
    assert!(!office.words.contains("Continue"));
    groups.archived.remove(&AGENT);
    office.window().follow_archive(&groups);
    office.frame(Vec::new());
    assert!(office.words.contains("Continue"));

    // Only Continue starts a new process. No old keys go to it.
    assert!(office.sessions()[0].ended);
    office.shows(AGENT, codex_box());
    let ctx = office.ctx.clone();
    office.window().start(&ctx, crate::chat::Go::Here);
    Held::until(|| {
        office.frame(Vec::new());
        office.window().primary.runs().then_some(())
    });
    office.rests();
    assert_eq!(office.window().master_process(), Some((140, false)));
    assert!(office.got(AGENT).is_empty());
}

/// Another window can start the agent anew. The words were for the program
/// before that.
#[test]
fn words_never_reach_the_next_process_of_an_agent() {
    let Some(mut office) = Office::open(AGENT) else {
        return;
    };
    office.types("rm");
    office.programs.lock().unwrap().sessions[0].pid += 1;
    let sessions = office.sessions();
    office.desk.follow(&sessions);
    office.types(" old");
    office.refuses();
    office.shows(AGENT, codex_box());
    office.rests();
    assert_eq!(office.got(AGENT), "");
    // The next line is for the new one, which has the keyboard.
    office.enters();
    office.types("new");
    office.gets(AGENT, "new");
}
