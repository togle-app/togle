//! A window beside a host that takes long to save a draft, refuses it, or is
//! gone in the middle.
use super::*;
use crate::{
    made_up_host::{MadeUpHost, frame},
    tasks::About,
};
use eframe::egui::{CentralPanel, Context, Id};
use std::{
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};
use togle_native_terminal::theme;
use togle_session::{
    PairedChat, PairedChatDraft, PairedDraftEdit, PairedDraftReply, PairedDraftRequest,
    SharedSession,
};

/// A frame that waits for the host gets its answer after this time, and the
/// test fails.
const STUCK: Duration = Duration::from_secs(20);
/// The tickets of the host.
const REPORT: u64 = 6;
const REPLY: u64 = 7;

/// Keeps a draft by the rules of the real host.
pub(in crate::devices) struct Book {
    pub copy: PairedChatDraft,
    log: Vec<String>,
    /// Nothing that changes something gets an answer.
    held: bool,
    /// Drafts get this answer.
    pub refused: Option<&'static str>,
    /// The host is gone with the next reply, before it goes out or after.
    dies: Option<bool>,
    /// The device has the reply.
    pub arrived: bool,
    /// The connection with the ticket of the reply.
    owner: Option<u64>,
    waited: bool,
}

impl Book {
    fn edit(&mut self, connection: u64, request: PairedDraftRequest) -> Option<Reply> {
        let edit = request.edit;
        if let Some(error) = self.refused {
            return Some(Reply::Error(error.into()));
        }
        if request.scope != self.copy.scope {
            return Some(Reply::Error("Pairing or agent changed.".into()));
        }
        if request.version != self.copy.version {
            return Some(Reply::Error("This draft changed.".into()));
        }
        let sends = matches!(edit, PairedDraftEdit::Send);
        if sends && self.dies == Some(false) {
            self.dies = None;
            return None;
        }
        match edit {
            PairedDraftEdit::Save { text, quote } => {
                self.log.push(format!("save {text}"));
                (self.copy.text, self.copy.quote) = (text, quote);
            }
            PairedDraftEdit::Clear { .. } => {
                self.log.push("clear".into());
                self.copy.pending = None;
            }
            PairedDraftEdit::Send => {
                let text = std::mem::take(&mut self.copy.text);
                self.log.push(format!("send {text}"));
                self.copy.pending = Some(PairedDraftReply {
                    id: "one".into(),
                    text,
                    quote: self.copy.quote.take(),
                });
            }
        }
        self.copy.version += 1;
        let draft = self.copy.clone();
        if !sends {
            return Some(Reply::PairedChatDraft(draft));
        }
        self.owner = Some(connection);
        self.dies
            .take()
            .is_none()
            .then_some(Reply::PairedChatDraftTicket {
                draft,
                ticket: Some(REPLY),
                notice: None,
            })
    }

    fn answer(&mut self, connection: u64, action: Action) -> Option<Reply> {
        Some(match action {
            Action::EditPairedChatDraft { request } => {
                return self.edit(connection, request);
            }
            Action::StartDeviceChatAction { request, .. } => {
                self.log.push(format!("{request:?}"));
                self.owner = Some(connection);
                Reply::DeviceChatTicket {
                    ticket: REPLY,
                    message_id: None,
                }
            }
            Action::StartDeviceRead { .. } => Reply::DeviceReadTicket(REPORT),
            Action::DeviceRead { ticket: REPORT } => Reply::PairedChat(Box::new(self.report())),
            Action::DeviceRead { ticket: REPLY } => {
                assert_eq!(self.owner, Some(connection), "another connection asked");
                match self.arrived {
                    true => Reply::Ok,
                    false => Reply::DeviceReadPending,
                }
            }
            other => panic!("unexpected {other:?}"),
        })
    }

    fn report(&self) -> PairedChat {
        PairedChat {
            can_send: true,
            draft: Some(self.copy.clone()),
            ..PairedChat::default()
        }
    }
}

/// A window with one conversation of a paired computer.
pub(in crate::devices) struct Desk {
    book: Arc<(Mutex<Book>, Condvar)>,
    pub ctx: Context,
    pub client: Client,
    window: refresh::Window,
    pub paired: PairedSessions,
    _host: MadeUpHost,
}

impl Desk {
    pub fn new() -> Self {
        let copy = PairedChatDraft {
            scope: "scope".into(),
            runner: "codex".into(),
            conversation: "a".repeat(64),
            version: 1,
            text: String::new(),
            quote: None,
            pending: None,
        };
        let book = Arc::new((
            Mutex::new(Book {
                copy,
                log: Vec::new(),
                held: false,
                refused: None,
                dies: None,
                arrived: false,
                owner: None,
                waited: false,
            }),
            Condvar::new(),
        ));
        let kept = Arc::clone(&book);
        let host = MadeUpHost::start(move |connection, action| {
            let (book, changed) = &*kept;
            let looks = matches!(
                action,
                Action::StartDeviceRead { .. } | Action::DeviceRead { .. }
            );
            let book = book.lock().unwrap();
            let held = |book: &mut Book| book.held && !looks;
            let (mut book, late) = changed.wait_timeout_while(book, STUCK, held).unwrap();
            book.waited |= late.timed_out();
            book.answer(connection, action)
        });
        let mut client = Client::connect(&host.endpoint).unwrap();
        client.call(Action::HostInfo).unwrap();
        let mut paired = PairedSessions {
            device: Some("one".into()),
            ..PairedSessions::default()
        };
        paired.select(("7".into(), "The task".into()));
        let mut desk = Self {
            book,
            ctx: Context::default(),
            client,
            window: refresh::Window::default(),
            paired,
            _host: host,
        };
        desk.window.prepare(&desk.ctx, &desk.client);
        desk.paired.read(&mut desk.client);
        desk.until("the conversation", |desk| {
            desk.paired.chat.local.saved.is_some()
        });
        desk
    }

    /// The other computer reports the session, so its conversation can show.
    pub fn list(&mut self) {
        self.paired.sessions = vec![SharedSession {
            key: "7".into(),
            group: None,
            title: "The task".into(),
            agent: "codex".into(),
            profile_label: None,
            folder: "/project".into(),
            state: "running".into(),
            waiting: false,
            updated_at: 101,
            can_read: true,
            can_send: true,
            terminal: true,
            elsewhere: false,
            archived: false,
            mine: true,
        }];
    }

    /// Draws the conversation on the page of its task, where someone just
    /// wrote `more`. Returns whether the frame came to its end.
    fn page(&mut self, more: &str, fails: bool) -> bool {
        let ctx = self.ctx.clone();
        frame(&ctx, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                let shown = self.paired.talk(ui, &mut self.client, |ui, pane| {
                    pane.chat.local.draft.push_str(more);
                    let about = About {
                        notes: "",
                        first: None,
                        done: false,
                        small: false,
                        focus: false,
                    };
                    pane.on_page(ui, Id::new("reply"), about, |_, _| {
                        assert!(!fails, "made up");
                        Vec::new()
                    })
                });
                assert!(shown.is_some(), "the session is gone");
            });
        })
    }

    pub fn with<R>(&self, change: impl FnOnce(&mut Book) -> R) -> R {
        let result = change(&mut self.book.0.lock().unwrap());
        self.book.1.notify_all();
        result
    }

    fn frame(&mut self) {
        self.window.prepare(&self.ctx, &self.client);
        self.paired.poll_request(&self.ctx, &mut self.client);
    }

    #[track_caller]
    pub fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            assert!(started.elapsed() < STUCK, "still no {what}");
            std::thread::sleep(Duration::from_millis(3));
            self.frame();
        }
        assert!(
            !self.with(|book| book.waited),
            "a frame waited for the host"
        );
    }

    fn write(&mut self, words: &str) {
        self.paired.chat.local.draft = words.into();
        self.paired.save_draft(&mut self.client);
        self.frame();
    }

    fn send(&mut self) {
        let text = self.paired.chat.local.draft.clone();
        let request = PairedChatAction::Send { text, quote: None };
        self.paired.chat_action(&mut self.client, request);
        self.frame();
    }

    pub fn text(&self) -> &str {
        &self.paired.chat.local.draft
    }

    pub fn log(&self) -> Vec<String> {
        self.with(|book| book.log.clone())
    }

    pub fn settled(&mut self) {
        self.until("answer", |desk| !desk.paired.changing());
    }
}

#[test]
fn someone_types_on_while_the_host_saves_and_only_the_newest_words_follow() {
    let mut desk = Desk::new();
    desk.with(|book| book.held = true);
    for words in ["F", "Fi", "Fix", "Fix it"] {
        desk.write(words);
    }
    assert!(!desk.paired.chat.draft_unsaved(), "it is on its way");
    assert!(desk.paired.has_unfinished_input());
    // A report from before has an older draft.
    desk.paired.read(&mut desk.client);
    let older = desk.with(|book| book.report());
    desk.paired.chat.confirm(older);
    assert_eq!(desk.text(), "Fix it");
    desk.with(|book| book.held = false);
    desk.settled();
    assert_eq!(desk.log(), ["save F", "save Fix it"]);
    assert_eq!(desk.text(), "Fix it");
    assert!(!desk.paired.chat.local.unsaved());
}

#[test]
fn a_reply_leaves_the_box_at_once_and_goes_out_after_its_words() {
    let mut desk = Desk::new();
    desk.with(|book| book.held = true);
    desk.write("Fix it");
    desk.send();
    assert_eq!(desk.text(), "");
    assert!(desk.paired.chat.sending && desk.paired.chat.waiting_for_receipt());
    // A second press and other words send nothing more.
    desk.write("Then push");
    desk.send();
    assert_eq!(desk.text(), "Then push");
    assert!(desk.log().is_empty());
    desk.with(|book| book.held = false);
    desk.settled();
    let all = ["save Fix it", "send Fix it", "save Then push"];
    assert_eq!(desk.log(), all);
    assert_eq!(desk.text(), "Then push");
    // The device answers on the ticket of the shared connection.
    assert!(desk.paired.chat.sending);
    desk.with(|book| book.arrived = true);
    desk.until("the end", |desk| !desk.paired.chat.sending);
    assert!(desk.paired.chat.notice.is_none());
    assert_eq!(desk.log(), all);
}

#[test]
fn a_draft_that_could_not_be_saved_brings_its_reply_back() {
    let mut desk = Desk::new();
    desk.with(|book| {
        book.held = true;
        book.refused = Some("The disk is full.");
    });
    desk.write("Fix it");
    desk.send();
    desk.write("Then push");
    desk.with(|book| book.held = false);
    desk.settled();
    assert_eq!(desk.text(), "Fix it\n\nThen push");
    assert_eq!(
        desk.paired.chat.notice.as_deref(),
        Some("The disk is full.")
    );
    assert!(!desk.paired.chat.sending && !desk.paired.chat.waiting_for_receipt());
    assert!(desk.paired.chat.draft_unsaved() && desk.log().is_empty());
}

#[test]
fn a_reply_without_an_answer_comes_back_only_if_it_did_not_go_out() {
    for went in [true, false] {
        let mut desk = Desk::new();
        desk.write("Fix it");
        desk.settled();
        desk.with(|book| {
            book.held = true;
            book.dies = Some(went);
        });
        desk.send();
        desk.write("Then push");
        assert!(desk.paired.chat.sending);
        desk.with(|book| book.held = false);
        desk.until("the loss", |desk| desk.paired.chat.check_send);
        desk.until("the report", |desk| !desk.paired.chat.check_send);
        let sent = desk
            .log()
            .iter()
            .filter(|row| *row == "send Fix it")
            .count();
        if went {
            assert_eq!((desk.text(), sent), ("Then push", 1));
            assert!(desk.paired.chat.waiting_for_receipt());
        } else {
            assert_eq!((desk.text(), sent), ("Fix it\n\nThen push", 0));
            assert!(!desk.paired.chat.waiting_for_receipt());
        }
    }
}

#[test]
fn a_conversation_out_of_sight_goes_on_and_keeps_its_words() {
    let mut desk = Desk::new();
    desk.with(|book| book.held = true);
    desk.write("Fix it");
    desk.send();
    desk.write("Then push");
    desk.paired.select(("8".into(), "Another task".into()));
    assert!(desk.text().is_empty() && !desk.paired.chat.sending);
    assert!(desk.paired.has_unfinished_input());
    desk.with(|book| book.held = false);
    desk.settled();
    assert_eq!(desk.log(), ["save Fix it", "send Fix it", "save Then push"]);
    desk.paired.select(("7".into(), "The task".into()));
    assert_eq!(desk.text(), "Then push");
    assert!(desk.paired.chat.waiting_for_receipt() && !desk.paired.chat.sending);
}

#[test]
fn stop_goes_out_after_the_words_before_it() {
    let mut desk = Desk::new();
    desk.with(|book| book.held = true);
    desk.write("Fix it");
    let stop = PairedChatAction::Stop {
        turn: Some("2".into()),
    };
    desk.paired.chat_action(&mut desk.client, stop);
    assert!(desk.paired.chat.sending);
    desk.with(|book| {
        book.held = false;
        book.arrived = true;
    });
    desk.until("the end", |desk| !desk.paired.chat.sending);
    // It still names the turn that was on the page.
    let stop = r#"Stop { turn: Some("2") }"#;
    assert_eq!(desk.log(), ["save Fix it", stop]);
    assert_eq!(desk.text(), "Fix it");
}

/// The pairing changed while a reply waited for its words to be saved. The
/// host knows the draft under a new name then, and an older one is in it.
#[test]
fn a_new_pairing_sends_nothing_that_waited_and_keeps_the_newer_words() {
    let mut desk = Desk::new();
    desk.write("Fix");
    desk.settled();
    desk.with(|book| book.held = true);
    desk.write("Fix it");
    desk.send();
    desk.with(|book| {
        book.copy.scope = "new".into();
        book.held = false;
    });
    desk.settled();
    assert_eq!(desk.text(), "Fix it");
    desk.paired.read(&mut desk.client);
    desk.until("the report", |desk| desk.paired.chat.local.changed_scope);
    // Someone has to look at both first, and nothing goes out by itself.
    for _ in 0..20 {
        desk.paired.save_draft(&mut desk.client);
        desk.send();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(desk.text(), "Fix it");
    assert_eq!(desk.log(), ["save Fix"]);
    assert_eq!(desk.with(|book| book.copy.text.clone()), "Fix");
    assert!(!desk.paired.changing());
}

/// The frame that has new letters fails in the middle of the page. The next
/// one still has them and saves them.
#[test]
fn a_page_that_fails_keeps_the_draft_and_the_host_gets_no_empty_one() {
    let mut desk = Desk::new();
    desk.list();
    theme::register_fonts(&desk.ctx);
    desk.write("Fix");
    desk.settled();

    assert!(!desk.page(" it", true));
    assert_eq!(desk.text(), "Fix it");
    for _ in 0..2 {
        assert!(desk.page("", false));
        desk.settled();
        assert_eq!(desk.text(), "Fix it");
        assert_eq!(desk.log(), ["save Fix", "save Fix it"]);
    }
    assert_eq!(desk.with(|book| book.copy.text.clone()), "Fix it");
}

#[test]
fn a_new_connection_loses_no_words() {
    let mut desk = Desk::new();
    desk.with(|book| book.held = true);
    desk.write("Fix it");
    let mut local = desk.paired.chat.leave().unwrap();
    assert!(local.reconnected());
    assert_eq!(local.draft, "Fix it");
    assert!(!local.changing() && local.unsaved());
    desk.with(|book| book.held = false);
}
