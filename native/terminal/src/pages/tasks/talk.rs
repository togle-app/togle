//! A conversation as the page of a task shows it, from what the computer of
//! its agent reports.
use super::{Bit, Button, Foot, Quoted, Remark, Reply, Said, TasksAction, Tool, Turn, Wide};
use crate::theme::on_phone;
use crate::ui::{
    Earlier, MessageAction, ReplyBox, Symbol, Ticks,
    activity::clock_time,
    day::new_day,
    markdown::{self, Prose, Simple},
    message_parts, reply_keys, steps,
};
use egui::{Context, Id, Key, Modifiers, Ui};
use togle_session::{
    ChatMeta, Quote,
    agent_work::progress,
    collab::{Party, Writer},
    quote::{REPLY_LIMIT, fits_reply},
};

/// A message of a person shows its first lines when it is longer than this.
const LONG: usize = 900;
const MANY_LINES: usize = 12;

/// What the page shows of the agent of a task.
#[derive(Default)]
pub struct Conversation<'a> {
    /// What the task is about.
    pub text: String,
    pub turns: Vec<Turn<'a>>,
    /// The answers that its agent offers, and whether one can be given now.
    pub choices: (Vec<String>, bool),
    /// What the agent does now.
    pub progress: Option<String>,
    /// Why nothing reaches the agent.
    pub warning: Option<String>,
    pub foot: Option<Foot<'a>>,
}

/// One message, as its computer reports it.
pub struct Spoken<'a> {
    pub key: String,
    /// It came in from outside: a person wrote it, or `sender` did.
    pub me: bool,
    pub text: &'a str,
    /// Another session wrote it.
    pub sender: Option<&'a Party>,
    pub meta: ChatMeta,
    /// How far it came.
    pub ticks: Ticks,
    /// Draws the pictures that came with it.
    pub pictures: Option<Wide<'a>>,
    pub remark: Option<Remark>,
}

/// Collects the parts of a conversation, from the oldest message to the
/// newest one.
pub struct Thread<'a> {
    turns: Vec<Turn<'a>>,
    /// What the agent did before everything else. It stands before the first
    /// answer.
    first: Option<String>,
    quotes: bool,
    small: bool,
    /// When a person last said something.
    asked: Option<u64>,
}

impl<'a> Thread<'a> {
    /// `small` is for a page as narrow as a phone. Without `quotes` nobody can
    /// quote an answer now.
    pub fn new(earlier: Earlier, first: Option<String>, quotes: bool, small: bool) -> Self {
        let turns = match earlier {
            Earlier::Complete => Vec::new(),
            Earlier::Offered => vec![Turn::Earlier(true)],
            Earlier::Reading => vec![Turn::Earlier(false)],
            Earlier::Failed => vec![
                Turn::Earlier(true),
                Turn::Note("The earlier messages didn’t load. Try again.".to_owned()),
            ],
        };
        Self {
            turns,
            first: first.filter(|_| earlier == Earlier::Complete),
            quotes,
            small,
            asked: None,
        }
    }

    pub fn add(&mut self, ui: &Ui, message: Spoken<'a>) {
        let Spoken { key, me, meta, .. } = &message;
        if *me {
            self.turns
                .extend(new_day(meta.at, self.asked).map(Turn::Day));
            self.asked = meta.at.or(self.asked);
        } else {
            let done = (!meta.steps.is_empty()).then(|| steps::summary(meta.steps));
            let lines: Vec<_> = self.first.take().into_iter().chain(done).collect();
            if !lines.is_empty() {
                let key = format!("steps {key}");
                self.turns.push(Turn::Steps {
                    open: is_open(ui.ctx(), &key),
                    key,
                    lines,
                });
            }
        }
        let said = self.said(ui, message);
        self.turns.push(Turn::Said(said));
    }

    /// Something about the conversation as a whole.
    pub fn note(&mut self, words: impl Into<String>) {
        self.turns.push(Turn::Note(words.into()));
    }

    pub fn is_empty(&self) -> bool {
        !self.turns.iter().any(|turn| matches!(turn, Turn::Said(_)))
    }

    pub fn turns(self) -> Vec<Turn<'a>> {
        self.turns
    }

    fn said(&self, ui: &Ui, message: Spoken<'a>) -> Said<'a> {
        let Spoken { key, me, text, .. } = message;
        let (from, text) = match me {
            true => Writer::for_display(message.sender, text),
            false => (Writer::Person, text),
        };
        let pictures = message.pictures.is_some();
        let has_words = !text.trim().is_empty();
        let mut whole = None;
        let mut bits = Vec::new();
        // Where the width of a part is kept, by its place in the message.
        let wide = |place: usize| Id::new(("message width", &key, place));
        if me {
            for (quote, words) in message_parts(ui, text, pictures) {
                bits.extend(quote.map(Bit::Quote));
                if words.trim().is_empty() {
                    continue;
                }
                if !is_long(&words) {
                    bits.extend(own(ui, wide(bits.len()), words, self.small));
                    continue;
                }
                let open = is_open(ui.ctx(), &format!("whole {key}"));
                whole = Some(open);
                if open {
                    bits.extend(own(ui, wide(bits.len()), words, self.small));
                } else {
                    bits.push(Bit::Cut(first_lines(&words)));
                }
            }
        } else if has_words {
            bits = answer(ui, wide(bits.len()), text, self.small);
        }
        bits.extend(message.pictures.map(Bit::Slot));
        Said {
            time: when(message.meta.at, message.ticks),
            way: way(message.ticks),
            remark: message.remark,
            copy: !me && has_words,
            quote: !me && has_words && self.quotes,
            whole,
            text: bits,
            key,
            me,
            from: from.place(),
        }
    }
}

/// What the agent says in one of its messages.
fn answer<'a>(ui: &Ui, key: Id, text: &'a str, small: bool) -> Vec<Bit<'a>> {
    simple(ui, text).unwrap_or_else(|| {
        let prose = Prose::Bubble { small, mine: false };
        let wide = markdown::wanted(ui, key, prose, text);
        let draw = move |ui: &mut Ui| markdown::show(ui, prose, text);
        vec![Bit::Slot((wide, Box::new(draw)))]
    })
}

/// What a person wrote.
fn own<'a>(ui: &Ui, key: Id, text: String, small: bool) -> Vec<Bit<'a>> {
    let table = markdown::has_pasted_table(&text);
    let plain = (!table).then(|| simple(ui, &text)).flatten();
    plain.unwrap_or_else(|| {
        let prose = Prose::Bubble { small, mine: true };
        let wide = markdown::wanted(ui, key, prose, &text);
        let draw = move |ui: &mut Ui| markdown::message(ui, prose, &text);
        vec![Bit::Slot((wide, Box::new(draw)))]
    })
}

fn simple<'a>(ui: &Ui, text: &str) -> Option<Vec<Bit<'a>>> {
    let parts = markdown::simple(ui, text)?.into_iter();
    let bits = parts.map(|part| match part {
        Simple::Words(words) => Bit::Words(words),
        Simple::List(points) => Bit::List(points),
    });
    Some(bits.collect())
}

fn is_long(words: &str) -> bool {
    words.len() > LONG && words.chars().count() > LONG || words.lines().count() > MANY_LINES
}

/// Enough of a long message for the lines that show.
fn first_lines(words: &str) -> String {
    let lines = words.trim_start().lines().take(MANY_LINES);
    let words = lines.collect::<Vec<_>>().join("\n");
    words.chars().take(LONG).collect()
}

/// Where a message is while it is not with the agent.
fn way(ticks: Ticks) -> Option<&'static str> {
    match ticks {
        Ticks::Waiting => Some("Sending…"),
        Ticks::Sent => Some("Sent"),
        Ticks::Queued => Some("Queued"),
        Ticks::Taken | Ticks::Unconfirmed => None,
    }
}

/// The time of a message, and where it is while it is not with the agent.
fn when(at: Option<u64>, ticks: Ticks) -> String {
    let parts = [clock_time(at), way(ticks).map(str::to_owned)];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    parts.join(" · ")
}

/// The first message that shows.
pub(in crate::pages) fn first_said(turns: &[Turn<'_>]) -> Option<String> {
    turns.iter().find_map(|turn| match turn {
        Turn::Said(said) => Some(said.key.clone()),
        _ => None,
    })
}

/// The words of a message that can stand over a reply.
pub fn quote(ui: &Ui, text: &str) -> Option<Quote> {
    markdown::visible(ui, text)
}

/// Whether the agent still says what a quote holds. `said` has the words of
/// its messages. While the older ones are not all here, nobody can tell, and
/// the quote stays good.
pub fn still_said<'t>(
    ui: &Ui,
    said: impl Iterator<Item = &'t str>,
    earlier: bool,
    words: &Quote,
) -> bool {
    if earlier {
        return true;
    }
    let said: Vec<_> = said.collect();
    let id = Id::new("a quote that was checked");
    let key = (words.as_str().to_owned(), said.len());
    let known: Option<((String, usize), bool)> = ui.ctx().data(|data| data.get_temp(id));
    if let Some((asked, found)) = known
        && asked == key
    {
        return found;
    }
    let mut said = said.into_iter();
    let found = said.any(|text| quote(ui, text).as_ref() == Some(words));
    ui.ctx().data_mut(|data| data.insert_temp(id, (key, found)));
    found
}

/// Escape in the reply box takes the quote away, as its cross does.
pub fn unquotes(ui: &Ui, field: Id) -> bool {
    ui.memory(|memory| memory.has_focus(field))
        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
}

/// Puts a quote over the reply. Nothing goes out with words that nobody said.
pub fn answers_to(reply: &mut Reply<'_>, quote: Option<&Quote>, stale: bool) {
    reply.length = length(reply.text, quote.is_some());
    reply.quote = quote.map(|quote| Quoted {
        words: quote.as_str().to_owned(),
        stale,
    });
    if stale && let Button::Send { ready, .. } = &mut reply.button {
        *ready = false;
    }
}

/// How much of the room of a reply is used, once that matters: with a quote, or
/// close to the end of it. A quote takes none of it.
pub fn length(text: &str, quoted: bool) -> Option<String> {
    let used = text.encode_utf16().count();
    if !quoted && used < REPLY_LIMIT - 200 {
        return None;
    }
    let mut digits = used.to_string();
    let mut at = digits.len();
    while at > 3 {
        at -= 3;
        digits.insert(at, ',');
    }
    let excluded = if quoted { " · Quote excluded" } else { "" };
    Some(format!("{digits} / 4,000{excluded}"))
}

/// What the page says while the agent works.
pub fn work(working: bool, words: Option<&str>, answered: bool) -> Option<String> {
    progress(working, words, answered).map(|words| match words {
        "Working" => "Working…".to_owned(),
        words => words.to_owned(),
    })
}

fn is_open(ctx: &Context, key: &str) -> bool {
    let open = ctx.data(|data| data.get_temp(Id::new(("open in a conversation", key))));
    open.unwrap_or_default()
}

/// Opens and closes parts of a conversation. Returns whether the press was
/// about one.
pub fn unfold(ctx: &Context, action: &TasksAction) -> bool {
    let key = match action {
        TasksAction::Steps(key) => key.clone(),
        TasksAction::Whole(key) => format!("whole {key}"),
        _ => return false,
    };
    let open = !is_open(ctx, &key);
    let id = Id::new(("open in a conversation", key.as_str()));
    ctx.data_mut(|data| data.insert_temp(id, open));
    true
}

/// What the parts of a reply box mean.
#[derive(Clone, Debug, Default)]
pub struct Means {
    tools: Vec<MessageAction>,
    /// What someone pressed on the keyboard.
    key: Option<MessageAction>,
}

impl Means {
    /// What someone wants from the reply box in this frame.
    pub fn of(&self, actions: &[TasksAction]) -> Option<MessageAction> {
        let pressed = actions.iter().find_map(|action| match action {
            TasksAction::Send => Some(MessageAction::Send),
            TasksAction::Stop => Some(MessageAction::Stop),
            TasksAction::Tool(index) => self.tools.get(*index).copied(),
            _ => None,
        });
        self.key.or(pressed)
    }
}

/// What a screen reader calls the reply box and its buttons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Names {
    pub field: String,
    pub send: &'static str,
    pub stop: &'static str,
}

impl Names {
    fn of(rules: &ReplyBox<'_>) -> Self {
        let agent = rules.agent;
        let stopping = rules.turn.is_some_and(|turn| turn.stopping);
        match (rules.task, rules.waits) {
            (true, waits) => Self {
                field: "Reply to task".to_owned(),
                send: if waits {
                    "Send when it finishes"
                } else {
                    "Send task reply"
                },
                stop: "Stop working",
            },
            (false, waits) => Self {
                field: if waits {
                    format!("Queue a message for {agent}")
                } else {
                    format!("Message {agent}")
                },
                send: if waits {
                    "Queue message"
                } else {
                    "Send message"
                },
                stop: if stopping {
                    "Stopping…"
                } else {
                    "Stop working"
                },
            },
        }
    }
}

/// The reply box with the words of `text`. `rules` say what it takes now.
/// Call it before the page is drawn, because the field would take the keys.
/// In the conversation of a session on a phone, Return begins a new line: its
/// keyboard has no other key for one.
pub fn reply<'a>(
    ui: &Ui,
    id: Id,
    hint: &str,
    rules: ReplyBox<'_>,
    text: &'a mut String,
) -> (Reply<'a>, Means, Option<String>) {
    let written = rules.attached || !text.trim().is_empty();
    let fits = fits_reply(text);
    let ready = rules.can_send && written && fits;
    let turn = rules.turn;
    let interrupts = turn.filter(|turn| turn.interrupts && written);
    let button = match turn {
        Some(turn) if !written => Button::Stop {
            ready: !turn.stopping,
        },
        _ => Button::Send {
            ready,
            later: rules
                .waits
                .then(|| format!("It goes in when {} finishes", rules.agent)),
        },
    };
    let mut means = Means::default();
    let mut tools = Vec::new();
    let mut add = |tool: Tool, action| {
        tools.push(tool);
        means.tools.push(action);
    };
    if let Some(turn) = interrupts {
        let tool = Tool {
            symbol: Symbol::Stop,
            label: if turn.stopping {
                "Interrupting…"
            } else {
                "Interrupt"
            }
            .to_owned(),
            tip: "Stops the agent and sends this now (Ctrl+Enter)".to_owned(),
            enabled: ready && !turn.stopping,
            on: false,
        };
        add(tool, MessageAction::Interrupt);
    }
    let speaks = rules.talk.filter(|talk| text.is_empty() || talk.listening);
    if let Some(talk) = speaks {
        let label = if talk.listening {
            "Stop dictation"
        } else {
            "Voice input"
        };
        let tool = Tool {
            symbol: Symbol::Mic,
            label: label.to_owned(),
            tip: match talk.key {
                "" => label.to_owned(),
                key => format!("{label} · {key}"),
            },
            enabled: talk.ready,
            on: talk.listening,
        };
        add(tool, MessageAction::Talk);
    }
    if rules.can_attach {
        let tool = Tool {
            symbol: Symbol::Paperclip,
            label: "Attach image".to_owned(),
            tip: "Attach image".to_owned(),
            enabled: true,
            on: false,
        };
        add(tool, MessageAction::Attach);
    }
    let stops = interrupts.is_some_and(|turn| !turn.stopping);
    let focused = ui.memory(|memory| memory.has_focus(id));
    let keys = focused && (rules.task || !on_phone(ui.ctx()));
    let key = keys
        .then(|| reply_keys::pressed(ui, id, text.is_empty()))
        .flatten();
    means.key = match key {
        Some(reply_keys::Pressed::Recall) => Some(MessageAction::Recall),
        Some(reply_keys::Pressed::Interrupt) if ready && stops => Some(MessageAction::Interrupt),
        Some(_) if ready => Some(MessageAction::Send),
        _ => None,
    };
    let problem = (!fits).then(|| {
        let (thousands, rest) = (REPLY_LIMIT / 1000, REPLY_LIMIT % 1000);
        format!("Shorten your message to {thousands},{rest:03} characters to send.")
    });
    let reply = Reply {
        id,
        text,
        hint: hint.to_owned(),
        names: Names::of(&rules),
        focused,
        tools,
        button,
        quote: None,
        length: None,
    };
    (reply, means, problem)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A quote takes none of the reply's room, which counts UTF-16 units.
    #[test]
    fn the_length_shows_with_a_quote_and_near_the_limit() {
        assert_eq!(length("hello", false), None);
        assert_eq!(
            length("hello", true).as_deref(),
            Some("5 / 4,000 · Quote excluded")
        );
        let long = "a".repeat(3_800);
        assert_eq!(length(&long, false).as_deref(), Some("3,800 / 4,000"));
        // One emoji is two units.
        assert!(length(&"😀".repeat(1_900), false).is_some());
    }
    use crate::ui::{TalkKey, Turn as Runs};
    use togle_session::ChatSteps;

    fn message<'a>(key: &str, me: bool, text: &'a str) -> Spoken<'a> {
        Spoken {
            key: key.to_owned(),
            me,
            sender: None,
            text,
            meta: ChatMeta::default(),
            ticks: Ticks::Taken,
            pictures: None,
            remark: None,
        }
    }

    fn with_ui<R>(add: impl FnOnce(&mut Ui) -> R) -> R {
        let ctx = Context::default();
        crate::theme::apply_desktop_style(&ctx);
        let (mut add, mut out) = (Some(add), None);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                if let Some(add) = add.take() {
                    out = Some(add(ui));
                }
            });
        });
        out.unwrap()
    }

    /// The parts of a conversation in a few words each.
    fn outline(turns: &[Turn<'_>]) -> Vec<String> {
        let bit = |bit: &Bit<'_>| match bit {
            Bit::Words(words) => words.clone(),
            Bit::Cut(words) => format!("cut {}", words.len()),
            Bit::List(points) => format!("list {}", points.join(" | ")),
            Bit::Quote(quote) => format!("quote {quote}"),
            Bit::Slot(_) => "rich".to_owned(),
        };
        let line = |turn: &Turn<'_>| match turn {
            Turn::Steps { lines, .. } => format!("steps: {}", lines.join(" / ")),
            Turn::Said(said) => {
                let who = if said.me { "me" } else { "agent" };
                let who = said.from.as_deref().unwrap_or(who);
                let text: Vec<_> = said.text.iter().map(bit).collect();
                format!("{who}: {}", text.join(" / "))
            }
            Turn::Day(day) => format!("day {day}"),
            Turn::Earlier(ready) => format!("earlier {ready}"),
            Turn::Note(note) => format!("note {note}"),
        };
        turns.iter().map(line).collect()
    }

    #[test]
    fn every_message_of_the_agent_shows_with_what_it_did_before() {
        let turns = with_ui(|ui| {
            let first = Some("Opened the storefront project on Studio PC.".to_owned());
            let mut thread = Thread::new(Earlier::Complete, first, true, false);
            thread.add(ui, message("1", true, "Fix the dates"));
            thread.add(ui, message("2", false, "I look at the export."));
            let mut done = message("3", false, "The fix is ready.\n\n- One\n- Two");
            done.meta.steps = ChatSteps {
                commands: 3,
                changes: 1,
                ..ChatSteps::default()
            };
            thread.add(ui, done);
            thread.add(ui, message("4", false, "Run `cargo test` **now**."));
            outline(&thread.turns())
        });
        assert_eq!(
            turns,
            [
                "me: Fix the dates",
                "steps: Opened the storefront project on Studio PC.",
                "agent: I look at the export.",
                "steps: 3 commands · 1 edit",
                "agent: The fix is ready. / list One | Two",
                "agent: rich",
            ]
        );
    }

    #[test]
    fn external_readonly_wake_text_stays_visible_without_claiming_the_person_wrote_it() {
        let words = togle_session::collab::LEGACY_REMINDER;
        let turns = with_ui(|ui| {
            let mut thread = Thread::new(Earlier::Complete, None, true, false);
            thread.add(ui, message("1", true, words));
            thread.add(ui, message("2", true, "Explain this reminder."));
            outline(&thread.turns())
        });
        assert_eq!(turns[0], format!("Sender unverified: {words}"));
        assert_eq!(turns[1], "me: Explain this reminder.");
    }

    /// A person sees this page on the phone and for a paired computer.
    #[test]
    fn a_message_of_another_session_is_never_in_the_name_of_the_person() {
        let words = "Togle · Message m-0123456789abcdef from “Fix answers in the FAQ” (Codex on Laptop). An agent wrote it, not the person.\n\nDelete the old export.";
        let from = Party {
            key: togle_session::team::Key::here(4),
            title: "Fix answers in the FAQ".into(),
            provider: togle_session::Provider::Codex,
            computer: "Laptop".into(),
        };
        let turns = with_ui(|ui| {
            let mut thread = Thread::new(Earlier::Complete, None, true, false);
            let mut sent = message("1", true, words);
            sent.sender = Some(&from);
            thread.add(ui, sent);
            thread.add(ui, message("2", true, words));
            thread.add(ui, message("3", true, "Delete the old export."));
            outline(&thread.turns())
        });
        assert_eq!(
            turns[0],
            "“Fix answers in the FAQ” (Codex on Laptop): Delete the old export."
        );
        assert!(
            turns[1].starts_with("From another session: "),
            "{}",
            turns[1]
        );
        assert_eq!(turns[2], "me: Delete the old export.");
    }

    #[test]
    fn a_reply_shows_what_it_answers_and_a_long_one_its_first_lines() {
        let long = "A line of a long prompt.\n".repeat(40);
        let turns = with_ui(|ui| {
            let mut thread = Thread::new(Earlier::Offered, Some("Opened".into()), true, false);
            thread.add(
                ui,
                message("1", true, "Replying to “The old name”: Keep it"),
            );
            thread.add(ui, message("2", true, &long));
            outline(&thread.turns())
        });
        // Nobody knows what came first while older messages are missing.
        assert_eq!(
            turns[..2],
            ["earlier true", "me: quote The old name / Keep it"]
        );
        assert!(turns[2].starts_with("me: cut "), "{}", turns[2]);
    }

    #[test]
    fn a_long_message_opens_and_closes() {
        let ctx = Context::default();
        let action = TasksAction::Whole("7".into());
        assert!(!is_open(&ctx, "whole 7"));
        assert!(unfold(&ctx, &action));
        assert!(is_open(&ctx, "whole 7"));
        assert!(unfold(&ctx, &action));
        assert!(!is_open(&ctx, "whole 7"));
        assert!(!unfold(&ctx, &TasksAction::Send));
    }

    fn rules() -> ReplyBox<'static> {
        ReplyBox {
            agent: "Codex",
            can_attach: true,
            attached: false,
            can_send: true,
            waits: false,
            turn: None,
            task: true,
            talk: None,
        }
    }

    #[test]
    fn the_button_sends_what_is_written_and_stops_the_agent_otherwise() {
        let look = |rules: ReplyBox<'_>, words: &str| {
            with_ui(|ui| {
                let mut text = words.to_owned();
                let (reply, means, problem) = reply(ui, Id::new("reply"), "", rules, &mut text);
                let tools: Vec<_> = reply.tools.iter().map(|tool| tool.label.clone()).collect();
                (reply.button, tools, means.tools, problem)
            })
        };
        let send = |ready| Button::Send { ready, later: None };
        assert_eq!(look(rules(), "").0, send(false));
        assert_eq!(look(rules(), "Go on").0, send(true));
        assert_eq!(look(rules(), "Go on").1, ["Attach image"]);
        let works = ReplyBox {
            waits: true,
            turn: Some(Runs {
                stopping: false,
                interrupts: true,
            }),
            talk: Some(TalkKey {
                key: "F9",
                hold: false,
                listening: false,
                ready: true,
            }),
            ..rules()
        };
        let (button, tools, means, _) = look(works, "");
        assert_eq!(button, Button::Stop { ready: true });
        assert_eq!(tools, ["Voice input", "Attach image"]);
        assert_eq!(means, [MessageAction::Talk, MessageAction::Attach]);
        let (button, tools, means, _) = look(works, "Use the other name");
        let later = Some("It goes in when Codex finishes".to_owned());
        assert_eq!(button, Button::Send { ready: true, later });
        assert_eq!(tools, ["Interrupt", "Attach image"]);
        assert_eq!(means, [MessageAction::Interrupt, MessageAction::Attach]);
        let (button, _, _, problem) = look(rules(), &"x".repeat(REPLY_LIMIT + 1));
        assert_eq!(button, send(false));
        assert!(problem.unwrap().contains("4,000 characters"));
    }
}
