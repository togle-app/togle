//! The private conversation about one message. It takes the whole screen and
//! looks like Ask Geni, which also answers beside a message on a computer.
use super::{Around, Effect, Inbox, data, follow};
use eframe::egui::{Id, Sense, Ui};
use togle_native_terminal::{
    pages::{
        accounts::{account, symbol},
        geni::{
            Above, Answer, Body, Compose, Geni, GeniAction, Head, Lead, Notice, Part, Room, Send,
            Step, Suggestion, Talk, Turn, Welcome, geni, notice, plain, rows,
        },
        inbox::{Here, TimesAction, TimesState, asks_for},
        today::day::clock_here,
    },
    ui::{
        GeniMark, Symbol,
        group::{InboxList, service_named},
        take_back,
    },
    view,
};
use togle_session::{INBOX_LIMIT, InboxCommand, InboxDiscussion, InboxRole, Service};

/// A press in an answer takes the draft at this place as the reply of the
/// message.
#[derive(Clone)]
struct Use(usize);

type Parts<'a> = Vec<Part<'a, Use>>;

/// What a suggestion of the empty conversation does.
enum Offer {
    /// Asks the agent of the message, for a draft of a reply or not.
    Ask { draft: bool },
    /// Leads to a form of the phone. The agent reads only its message, so it
    /// can neither make a task nor look into a calendar.
    Lead(Effect),
}

/// Where "Find a meeting time" leads: to what the card of the letter opens, or
/// to a new meeting about the letter.
fn meeting(item: &data::Item<'_>, around: &Around<'_>) -> Option<Effect> {
    if !around.plans {
        return None;
    }
    let subject = item.data.title.clone();
    let asked = item.data.meeting.as_ref().and_then(|request| {
        let card = (around.offer)((item.host.id, item.host.name), request)?;
        let action = match card.times.state {
            TimesState::Offered { .. } => TimesAction::Review,
            TimesState::Sent { .. } => TimesAction::Open,
            TimesState::Blocked { .. } => return None,
        };
        Some((request.clone(), action))
    });
    Some(match asked {
        Some((request, action)) => Effect::Meeting {
            host: item.host.id.to_owned(),
            subject,
            request,
            action,
        },
        None => Effect::FindTime(subject),
    })
}

/// The turns of a conversation, and the words that belong to each.
#[derive(Default)]
struct Said<'a> {
    turns: Vec<Turn<'a, Use>>,
    copies: Vec<String>,
    /// The drafts of a reply, for [`Use`].
    drafts: Vec<String>,
}

impl<'a> Said<'a> {
    fn begin(&mut self, question: Option<String>, parts: Parts<'a>) {
        self.turns.push(Turn {
            question,
            answer: Answer::Open(parts),
            copy: false,
        });
        self.copies.push(String::new());
    }

    /// Adds to the answer of the last question.
    fn add(&mut self, parts: Parts<'a>, words: &str) {
        let (Some(turn), Some(copy)) = (self.turns.last_mut(), self.copies.last_mut()) else {
            return;
        };
        if let Answer::Open(said) = &mut turn.answer {
            said.extend(parts);
        }
        if !words.is_empty() {
            turn.copy = true;
            if !copy.is_empty() {
                copy.push_str("\n\n");
            }
            copy.push_str(words);
        }
    }

    fn read(&mut self, view: &InboxDiscussion) {
        let (here, clock) = (Here::now(), clock_here());
        let talked = view.turns.iter().any(|one| one.role != InboxRole::Update);
        let mut open = false;
        for (at, one) in view.turns.iter().enumerate() {
            let when = here.moment(one.at);
            // What someone asked today needs no date.
            let old = clock.day(one.at) != clock.today();
            let old = old.then(|| Part::Small(when.clone()));
            let key = Id::new(("inbox-said", &view.channel, one.at, at));
            match one.role {
                InboxRole::Question => {
                    self.begin(Some(one.text.clone()), old.into_iter().collect());
                    open = true;
                }
                // The page of the message has them. Only a conversation says
                // when each one came.
                InboxRole::Update if !talked => {}
                InboxRole::Update => {
                    let (_, words) = one.text.split_once('\n').unwrap_or(("", &one.text));
                    let when = format!("Update · {when}");
                    self.begin(None, vec![Part::Small(when), plain(words)]);
                    open = false;
                }
                InboxRole::Answer | InboxRole::Draft => {
                    if !std::mem::replace(&mut open, true) {
                        self.begin(None, old.into_iter().collect());
                    }
                    if one.role == InboxRole::Answer {
                        self.add(vec![Part::Prose(key, one.text.clone())], &one.text);
                        continue;
                    }
                    let take = Part::Step(Step {
                        words: "Use this draft".to_owned(),
                        symbol: Symbol::Reply,
                        size: 14.,
                        press: Use(self.drafts.len()),
                    });
                    let parts = vec![Part::Quote(one.text.clone()), take];
                    self.drafts.push(one.text.clone());
                    self.add(parts, &one.text);
                }
            }
        }
        if view.waiting {
            let working = Part::Working {
                words: "Working…".to_owned(),
                phase: view::phase(&view.channel),
            };
            let last = view.turns.last();
            if last.is_some_and(|one| one.role == InboxRole::Question) {
                self.add(vec![working], "");
            } else {
                // Its computer keeps a question together with the answer.
                let asked = view.note.as_ref().and_then(|note| note.asked.as_ref());
                self.begin(asked.map(|asked| asked.text.clone()), vec![working]);
            }
        }
    }
}

/// Draws the conversation, and says what someone or the page needs next.
pub(super) fn show(
    inbox: &mut Inbox,
    ui: &mut Ui,
    report: &InboxList<'_>,
    around: &Around<'_>,
) -> Option<Effect> {
    let ctx = ui.ctx().clone();
    let Some((host, access)) = inbox.talk.selected() else {
        inbox.conversation = false;
        return None;
    };
    let (host, access) = (host.to_owned(), access.clone());
    let mut items = report.items.iter();
    let item = items.find(|row| row.host.id == host && row.data.access.as_ref() == Some(&access));
    let Some(item) = item else {
        // Nobody shares it anymore.
        inbox.talk.close();
        inbox.conversation = false;
        return None;
    };
    if take_back(&ctx) {
        inbox.leave_talk();
        ctx.request_repaint();
        return None;
    }

    let service = service_named(&item.data.source);
    let account = account(&item.data.source, service);
    let reader = service.map_or("the service", Service::label);
    let p = view::colors(ui);
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, Sense::hover());
    let room = Room {
        width: rect.width(),
        height: rect.height(),
        window: ctx.content_rect().height(),
        narrow: true,
    };

    let busy = inbox.talk.waits();
    let email = service == Some(Service::Email);
    let leads = if email {
        let words = "Find a meeting time";
        meeting(item, around).map(|to| (Symbol::Calendar2, words, to))
    } else {
        let task = data::new_task(inbox, item, around);
        task.map(|origin| (Symbol::Tasks, "Create a task", Effect::MakeTask(origin)))
    };
    let mut none = String::new();
    let (known, draft) = match inbox.talk.talk() {
        Some((known, draft)) => (Some(known), draft),
        None => (None, &mut none),
    };
    let mut said = Said::default();
    match known {
        Some(view) => said.read(view),
        None => said.begin(
            None,
            vec![Part::Working {
                words: "Reading the conversation…".to_owned(),
                phase: view::phase(&host),
            }],
        ),
    }
    // A new turn comes into view. Someone who reads an earlier one stays.
    let last = known.map(|view| {
        let last = view.turns.last().map(|one| one.at);
        (view.channel.clone(), last, view.waiting)
    });
    let reveal = last.is_some() && last != inbox.revealed;

    let can_ask = known.is_some_and(|view| view.can_ask);
    let waiting = known.is_some_and(|view| view.waiting);
    let stops = known.is_some_and(|view| view.note.is_some());
    let long = draft.trim().chars().count() > INBOX_LIMIT;
    let mut notes = Vec::new();
    let mut say = |ink, words: String| {
        notes.push(notice(
            p,
            Notice {
                symbol: Symbol::Info,
                ink,
                words,
                press: None,
                close: None,
            },
        ));
    };
    if let Some(words) = known.and_then(|view| view.notice.clone()) {
        say(p.warn, words);
    }
    if known.is_some() && !can_ask {
        let words = "Run a check first. Questions need a confirmed service connection.";
        say(p.muted, words.to_owned());
    }
    if long {
        let (thousands, rest) = (INBOX_LIMIT / 1000, INBOX_LIMIT % 1000);
        let words = format!("Shorten your question to {thousands},{rest:03} characters to send.");
        say(p.warn, words);
    }

    let thread = if email { "email" } else { "thread" };
    let mut offers = Vec::new();
    if can_ask {
        offers.push((
            service.map_or(Symbol::Inbox, symbol),
            format!("Summarize this {thread}"),
            Offer::Ask { draft: false },
        ));
        let reply = asks_for(service, "");
        offers.push((Symbol::Reply, reply, Offer::Ask { draft: true }));
    }
    if known.is_some() {
        let leads = leads.map(|(symbol, words, to)| (symbol, words.to_owned(), Offer::Lead(to)));
        offers.extend(leads);
    }
    let suggestions = offers.iter().map(|(symbol, words, _)| Suggestion {
        symbol: *symbol,
        words: words.clone(),
    });
    let suggestions = suggestions.collect();
    let above = Above::Item {
        symbol: service.map_or(Symbol::Inbox, symbol),
        title: item.data.title.clone(),
        place: format!("{account} · This thread only"),
        open: None,
        pinned: None,
        back: "Back to Inbox".to_owned(),
    };
    let field = Id::new(("inbox-talk", &host, &access.grant));
    let page = Geni {
        name: around.name.to_owned(),
        manage: false,
        mark: GeniMark::Online { turning: true },
        head: Head::Plain,
        body: Body::Talk(Talk {
            above: vec![above],
            trail: Vec::new(),
            welcome: Welcome {
                tasks: false,
                title: "How can I help here?".to_owned(),
                text: "This conversation stays with the original thread.".to_owned(),
                suggestions,
                extra: 0,
            },
            earlier: None,
            older: known.is_some_and(|view| view.earlier.is_some() && !view.waiting),
            turns: said.turns,
            reveal,
            notes,
            notices: None,
            compose: Compose {
                id: field,
                rows: rows(ui, draft, rect.width()),
                hint: "Ask about this thread…".to_owned(),
                focused: ctx.memory(|memory| memory.has_focus(field)),
                lead: Lead::Scope("Only in this conversation".to_owned()),
                meeting: None,
                clears: false,
                talk: None,
                send: match () {
                    () if busy => Send::Busy,
                    () if waiting && stops => Send::Stop,
                    () if waiting => Send::Busy,
                    () if !can_ask || long || draft.trim().is_empty() => Send::Empty,
                    () => Send::Ready,
                },
                draft,
                note: format!("Nothing is sent to {reader}."),
            },
        }),
    };
    let seen = view::show(ui, rect, geni(p, page, room));
    inbox.revealed = last.or(inbox.revealed.take());

    let mut effect = None;
    for action in seen.actions {
        ctx.request_repaint();
        match action {
            GeniAction::Close | GeniAction::Main => {
                inbox.leave_talk();
                return None;
            }
            GeniAction::Sessions => effect = Some(Effect::Sessions),
            GeniAction::Settings => effect = Some(Effect::Settings),
            GeniAction::Older => {
                let view = inbox.talk.view();
                if let Some(before) = view.and_then(|view| view.earlier.clone()) {
                    inbox.talk.tell(InboxCommand::Earlier { before });
                }
            }
            GeniAction::Stop => inbox.talk.tell(InboxCommand::Stop),
            GeniAction::Send => {
                let words = inbox.talk.talk().map(|(_, draft)| draft.trim().to_owned());
                ask(inbox, words.unwrap_or_default(), false);
            }
            GeniAction::Suggest(at) => {
                if at < offers.len() {
                    match offers.remove(at) {
                        (_, words, Offer::Ask { draft }) => ask(inbox, words, draft),
                        (_, _, Offer::Lead(to)) => effect = Some(to),
                    }
                }
            }
            GeniAction::Copy(at) => {
                if let Some(words) = said.copies.get(at) {
                    ctx.copy_text(words.clone());
                }
            }
            GeniAction::Do(Use(at)) => {
                if let Some(words) = said.drafts.get(at) {
                    take_draft(inbox, words);
                    return None;
                }
            }
            _ => {}
        }
    }
    inbox.show_note(&ctx);
    effect.or_else(|| follow(inbox, &ctx, report, around.ready))
}

pub(super) fn ask(inbox: &mut Inbox, text: String, draft: bool) {
    let Some(revision) = inbox.talk.view().map(|view| view.revision.clone()) else {
        return;
    };
    if text.is_empty() {
        return;
    }
    inbox.tell(InboxCommand::Ask {
        revision,
        text,
        draft,
    });
}

/// Goes back to the message with this reply in its box. Words that someone
/// wrote there stay until they choose the other ones.
fn take_draft(inbox: &mut Inbox, words: &str) {
    inbox.leave_talk();
    let Some(paper) = inbox.paper() else {
        return;
    };
    paper.open = true;
    if paper.reply.trim().is_empty() {
        paper.reply = words.to_owned();
        paper.typed();
    } else if paper.reply.trim() != words.trim() {
        paper.suggested = Some(words.to_owned());
    }
}
