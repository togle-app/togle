//! The conversation with the agent of a source that another computer shares.
//! That computer keeps it, so these are the agent's own words, and not the
//! answers that the panel makes from the reports of this computer's agents.
use super::{answers, past};
use crate::{
    pages::{
        accounts::{
            Area,
            panel::{self as direct, Part, Tab},
            scope::Recipient,
        },
        geni::{Send, rows},
        recover::{self, Recovery},
        today::day::clock_here,
    },
    view,
};
use egui::{Id, Ui};
use togle_session::{INBOX_LIMIT, InboxDiscussion, InboxRole, InboxTurn, planner::agenda::Clock};

/// The conversation as the device has it now.
pub struct Talk<'a> {
    pub who: &'a Recipient,
    /// The name of the button that leads back.
    pub back: String,
    /// None until its computer sent it.
    pub view: Option<&'a InboxDiscussion>,
    pub draft: &'a mut String,
    /// The box of the draft.
    pub field: Id,
    /// Something that someone did has not gone out yet.
    pub busy: bool,
    /// Someone wants to see what the agent said before the first question.
    pub before: bool,
    /// Scrolls to the last question in this frame.
    pub reveal: bool,
}

pub(super) fn identity(one: &Recipient) -> direct::Identity {
    direct::Identity {
        mark: answers::mark(one.reader.provider),
        name: one.reader.name(),
        sources: one.sources_words(),
        ready: one.ready(),
    }
}

/// What stands in the place of a chat whose agent can't answer.
pub(super) fn away(one: &Recipient, recover: Vec<Recovery>) -> direct::Content<'static> {
    let help = match one.online {
        false => format!("Reconnect {} to continue here.", one.reader.host_name),
        true => "Review this connection to continue.".to_owned(),
    };
    let (state, help) = match recover::waiting(&recover) {
        Some(waits) => (waits.title.to_owned(), waits.page.to_owned()),
        None => (one.standing().words().to_owned(), help),
    };
    direct::Content::Unavailable {
        state,
        words: format!("{help} Your question stays with this agent."),
        recover,
    }
}

/// The words of a question that the empty chat offers.
pub fn suggestion(at: usize) -> Option<&'static str> {
    let all = answers::account_suggestions(Area::Inbox);
    all.get(at).map(|one| one.1)
}

/// Where the last question and its answer begin.
fn begins(view: &InboxDiscussion) -> usize {
    let asks = |turn: &InboxTurn| turn.role == InboxRole::Question;
    let last = view.turns.last().is_some_and(asks);
    match view.turns.iter().rposition(asks) {
        Some(at) if last || !view.waiting => at,
        // The question that waits is not among the turns yet.
        _ => view.turns.len(),
    }
}

/// Nobody asked anything yet, so what the agent said stands behind a button,
/// as on the agent's own computer.
pub fn hides(view: &InboxDiscussion, before: bool) -> bool {
    !before && !view.waiting && begins(view) == view.turns.len()
}

/// The panel of an agent that this device may talk to.
pub fn panel<'a>(ui: &Ui, width: f32, talk: Talk<'a>) -> direct::Panel<'a> {
    let (who, back) = (talk.who, talk.back.clone());
    let content = match who.ready() {
        true => direct::Content::Chat(chat(ui, width, talk)),
        // A device that only reads has no profile of the computer's check.
        false => away(who, Vec::new()),
    };
    direct::Panel {
        title: who.title(),
        back: Some(back),
        body: direct::Body::Chat {
            identity: identity(who),
            tab: Tab::Chat,
            content,
        },
    }
}

/// The panel once the computer does not share the agent as it was.
pub fn changed<'a>(back: String) -> direct::Panel<'a> {
    direct::Panel {
        title: format!("{} agents", Area::Inbox.name()),
        back: Some(back),
        body: direct::Body::Changed,
    }
}

/// The last question with what the agent answered. None before the first one.
fn current(
    who: &Recipient,
    view: &InboxDiscussion,
    turns: &[InboxTurn],
    clock: &Clock,
) -> Option<direct::Turn> {
    // Its computer keeps a question together with the answer.
    let asked = view.note.as_ref().and_then(|note| note.asked.as_ref());
    let asked = asked.filter(|_| view.waiting);
    let mut question = asked.map(|asked| asked.text.clone());
    let mut parts = Vec::new();
    let mut copy: Vec<&str> = Vec::new();
    for (at, one) in turns.iter().enumerate() {
        match one.role {
            InboxRole::Question => question = Some(one.text.clone()),
            InboxRole::Answer => {
                let key = Id::new(("agent-said", &view.channel, one.at, at));
                parts.push(Part::Prose(key, one.text.clone()));
                copy.push(&one.text);
            }
            InboxRole::Draft => {
                parts.push(Part::Quote(one.text.clone()));
                copy.push(&one.text);
            }
            InboxRole::Update => {
                let update = past::turn(one, past::when(clock, one.at));
                parts.push(Part::Small(update.when));
                parts.push(Part::Words(update.text));
            }
        }
    }
    if view.waiting {
        parts.push(working("Working…", &view.channel));
    }
    if question.is_none() && parts.is_empty() {
        return None;
    }
    parts.extend(view.notice.clone().map(Part::Warning));
    Some(turn(who, question, parts, copy.join("\n\n")))
}

fn working(words: &str, key: &str) -> Part {
    Part::Working {
        words: words.to_owned(),
        phase: view::phase(key),
    }
}

fn turn(who: &Recipient, question: Option<String>, parts: Vec<Part>, copy: String) -> direct::Turn {
    direct::Turn {
        question,
        answer: Some(direct::Answer {
            mark: answers::mark(who.reader.provider),
            by: answers::by(who),
            parts,
            copy,
        }),
    }
}

fn chat<'a>(ui: &Ui, width: f32, talk: Talk<'a>) -> direct::Chat<'a> {
    let (who, before, field) = (talk.who, talk.before, talk.field);
    let draft = talk.draft;
    let clock = clock_here();
    let can_ask = talk.view.is_some_and(|view| view.can_ask);
    let mut chat = Parts::default();
    match talk.view {
        None => {
            let parts = vec![working("Reading the conversation…", &who.ticket)];
            chat.turns.push(turn(who, None, parts, String::new()));
        }
        Some(view) => chat.read(who, view, before, &clock),
    }
    let waiting = talk.view.is_some_and(|view| view.waiting);
    let stops = talk.view.is_some_and(|view| view.note.is_some());
    let long = draft.trim().chars().count() > INBOX_LIMIT;
    let note = if long {
        let (thousands, rest) = (INBOX_LIMIT / 1000, INBOX_LIMIT % 1000);
        format!("Shorten your question to {thousands},{rest:03} characters to send.")
    } else if talk.view.is_some() && !can_ask {
        "Run a check first. Questions need a confirmed service connection.".to_owned()
    } else {
        String::new()
    };
    direct::Chat {
        warning: chat.warning,
        recover: Vec::new(),
        past: chat.past,
        welcome: chat.welcome,
        turns: chat.turns,
        reveal: talk.reveal,
        compose: direct::Compose {
            id: field,
            rows: rows(ui, draft, width),
            hint: format!("Ask the {}…", who.title()),
            focused: ui.memory(|memory| memory.has_focus(field)),
            scope: who.sources_words(),
            send: match () {
                () if talk.busy => Send::Busy,
                () if waiting && stops => Send::Stop,
                () if waiting => Send::Busy,
                () if !can_ask || long || draft.trim().is_empty() => Send::Empty,
                () => Send::Ready,
            },
            note,
            draft,
        },
    }
}

/// What stands above the box.
#[derive(Default)]
struct Parts {
    warning: Option<String>,
    past: Option<direct::Past>,
    welcome: Option<direct::Welcome>,
    turns: Vec<direct::Turn>,
}

impl Parts {
    fn read(&mut self, who: &Recipient, view: &InboxDiscussion, before: bool, clock: &Clock) {
        let (old, now) = view.turns.split_at(begins(view));
        self.turns.extend(current(who, view, now, clock));
        if self.turns.is_empty() {
            self.warning.clone_from(&view.notice);
            let mut welcome = answers::account_welcome(who);
            if !view.can_ask {
                welcome.suggestions.clear();
            }
            self.welcome = Some(welcome);
        }
        if old.is_empty() && view.earlier.is_none() {
            return;
        }
        self.past = Some(match hides(view, before) {
            true => direct::Past {
                more: true,
                ..direct::Past::default()
            },
            false => direct::Past {
                turns: old
                    .iter()
                    .map(|one| past::turn(one, past::when(clock, one.at)))
                    .collect(),
                more: view.earlier.is_some() && !view.waiting,
                ..direct::Past::default()
            },
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::accounts::scope::{Access, Reader, Source, Sources, recipients};
    use togle_session::{InboxAsked, InboxNote, Service};

    fn who() -> Recipient {
        let sources = Sources {
            sources: vec![Source {
                account: "Work".into(),
                service: Service::Email,
                reader: Reader {
                    host: "desk".into(),
                    host_name: "Studio PC".into(),
                    ..Reader::default()
                },
                version: "Email".into(),
                access: Access::Full,
                online: true,
                issue: None,
                stale: false,
            }],
            ..Sources::default()
        };
        recipients(&sources, Area::Inbox).remove(0)
    }

    fn view(turns: &[(InboxRole, &str)]) -> InboxDiscussion {
        let turns = turns.iter().zip(1..).map(|((role, text), at)| InboxTurn {
            role: *role,
            text: (*text).into(),
            at,
            run: None,
        });
        InboxDiscussion {
            channel: "work".into(),
            can_ask: true,
            note: Some(InboxNote::default()),
            turns: turns.collect(),
            ..InboxDiscussion::default()
        }
    }

    fn read(view: &InboxDiscussion, before: bool) -> Parts {
        let mut parts = Parts::default();
        let zone = chrono_tz::UTC;
        parts.read(&who(), view, before, &Clock { now: 100, zone });
        parts
    }

    #[test]
    fn updates_wait_behind_the_button_until_someone_asks() {
        let mut view = view(&[(InboxRole::Update, "Invoice\nPay it")]);
        assert!(hides(&view, false) && !hides(&view, true));
        let chat = read(&view, false);
        let past = chat.past.unwrap();
        assert!(past.more && past.turns.is_empty());
        let welcome = chat.welcome.unwrap();
        assert_eq!(welcome.title, "Work · Inbox");
        assert!(
            welcome
                .text
                .starts_with("Talk directly to the agent on Studio PC.")
        );
        assert_eq!(welcome.suggestions.len(), 2);
        // The button shows what is here. Nothing came before that.
        let past = read(&view, true).past.unwrap();
        assert!(!past.more && past.turns[0].when.starts_with("Update · "));
        // Without a check there is nothing to ask about.
        view.can_ask = false;
        let welcome = read(&view, false).welcome.unwrap();
        assert!(welcome.suggestions.is_empty());
    }

    #[test]
    fn the_last_question_stands_with_its_answer_below_the_others() {
        use InboxRole::{Answer, Question, Update};
        let mut view = view(&[
            (Question, "First?"),
            (Answer, "One."),
            (Question, "Second?"),
            (Answer, "Two."),
            (Update, "Invoice\nPay it"),
        ]);
        view.earlier = Some("9".into());
        let chat = read(&view, false);
        let past = chat.past.unwrap();
        assert!(past.more && chat.welcome.is_none());
        assert_eq!(past.turns.len(), 2);
        assert_eq!(chat.turns.len(), 1);
        assert_eq!(chat.turns[0].question.as_deref(), Some("Second?"));
        let answer = chat.turns[0].answer.as_ref().unwrap();
        assert_eq!(answer.copy, "Two.");
        assert!(matches!(&answer.parts[0], Part::Prose(_, words) if words == "Two."));
        assert!(matches!(&answer.parts[1], Part::Small(when) if when.starts_with("Update · ")));
    }

    #[test]
    fn a_question_that_waits_shows_once() {
        use InboxRole::{Answer, Question};
        let mut view = view(&[(Question, "First?"), (Answer, "One.")]);
        view.waiting = true;
        view.note.as_mut().unwrap().asked = Some(InboxAsked {
            text: "Second?".into(),
            draft: false,
        });
        view.earlier = Some("9".into());
        let chat = read(&view, false);
        assert_eq!(chat.turns[0].question.as_deref(), Some("Second?"));
        let past = chat.past.unwrap();
        // The parts before it are read once the answer is there.
        assert!(past.turns.len() == 2 && !past.more);
        let answer = chat.turns[0].answer.as_ref().unwrap();
        assert!(matches!(answer.parts[..], [Part::Working { .. }]));
        // Its answer did not come.
        view.waiting = false;
        view.notice = Some("The agent could not save a reply.".into());
        let chat = read(&view, false);
        let answer = chat.turns[0].answer.as_ref().unwrap();
        assert!(matches!(answer.parts.last(), Some(Part::Warning(_))));
        assert_eq!(chat.turns[0].question.as_deref(), Some("First?"));
    }
}
