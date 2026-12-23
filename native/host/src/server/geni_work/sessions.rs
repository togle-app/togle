//! Sessions: what agents did, what they wait for, and the changes that
//! someone can review.
use super::{
    Host, Need, Question, Row, Step,
    log::Note,
    registry::{Args, Operation, change, open, read},
    review::{self, Change, Draft, Order, YOLO_TIME, check_message},
    told, topics,
};
use crate::geni::goals::{Sessions, act::Act};
use anyhow::Result;
use serde_json::{Value, json};
#[cfg(feature = "reach-setup")]
use std::time::Duration;
use togle_session::{
    Action, GroupChange,
    geni_work::{Detail, Fact, Kept, Line, Open, Review, Show, TEXT_LIMIT, Wish, Words},
    goals::GoalTarget,
};

/// One page of a list, in rows and in characters.
const PAGE: usize = 16;
const PAGE_TEXT: usize = 4_200;
/// What one reading of a session may tell the model.
const READ_TEXT: usize = 3_900;
const OUTSIDE: &str = "This session runs outside Togle. Continue it in Agents first.";

pub(super) const OPERATIONS: &[Operation] = &[
    read(
        "sessions.list",
        "List agent sessions, or find some by their title, agent, computer, project or state",
        Need::Chat,
        "query? page?",
        list,
    ),
    read(
        "session.status",
        "Read what one session does right now",
        Need::Chat,
        "session",
        status,
    ),
    read(
        "session.read",
        "Read recent messages in a session. Use page for earlier ones.",
        Need::Chat,
        "session page?",
        messages,
    ),
    read(
        "session.requests",
        "Read the questions and commands that a session waits with",
        Need::Terminal,
        "session",
        requests,
    ),
    read(
        "session.usage",
        "Read how full the context of a session is",
        Need::Chat,
        "session",
        context,
    ),
    read(
        "sessions.ask",
        "Let the user choose when several sessions match. They appear as quick replies.",
        Need::Chat,
        "sessions",
        ask,
    ),
    open(
        "session.open",
        "Open a session in Togle",
        Need::Chat,
        "session",
        show,
    ),
    change(
        "session.send",
        "Send a message to an agent. A busy agent gets it after its turn.",
        Need::Terminal,
        "session text",
        |host, question, args| {
            let row = host.row_now(question, args.text("session"))?;
            message(question, &row, args.text("text"), false)
        },
    ),
    change(
        "session.interrupt",
        "Stop the current turn of an agent and send it a message",
        Need::Terminal,
        "session text",
        |host, question, args| {
            let row = host.row_now(question, args.text("session"))?;
            message(question, &row, args.text("text"), true)
        },
    ),
    change(
        "session.reply",
        "Answer a question of an agent in the user's words",
        Need::Terminal,
        "session request text",
        |host, question, args| {
            let (row, open) = host.request_now(question, args)?;
            answer(question, &row, &open, args.text("text"))
        },
    ),
    change(
        "session.choose",
        "Answer a question of an agent with one of its choices",
        Need::Terminal,
        "session request choice",
        |host, question, args| {
            let (row, open) = host.request_now(question, args)?;
            choose(question, &row, &open, args.position("choice"))
        },
    ),
    change(
        "session.decide",
        "Allow a command of an agent once, or refuse it",
        Need::Terminal,
        "session request? allow",
        |host, question, args| {
            let (row, open) = host.request_now(question, args)?;
            decide(&row, &open, args.flag("allow") == Some(true))
        },
    ),
    change(
        "session.yolo",
        "Turn YOLO of an agent on for up to 10 minutes, or off",
        Need::Yolo,
        "session enabled",
        |host, question, args| {
            let row = host.row_now(question, args.text("session"))?;
            yolo(&row, args.flag("enabled") == Some(true))
        },
    ),
    change(
        "session.stop",
        "Stop the current turn of an agent",
        Need::Terminal,
        "session",
        |host, question, args| {
            let row = host.row_now(question, args.text("session"))?;
            stop(&row, None)
        },
    ),
    change(
        "sessions.answer",
        "Send one answer to several agents that asked the same question",
        Need::Terminal,
        "sessions text",
        |host, question, args| {
            let mut rows = Vec::new();
            for id in args.list("sessions") {
                rows.push(host.row_now(question, id)?);
            }
            together(question, &rows, args.text("text"))
        },
    ),
    change(
        "session.rename",
        "Rename a session",
        Need::Owner,
        "session name",
        rename,
    ),
    read(
        "queue.list",
        "List the messages that wait for an agent",
        Need::Chat,
        "session",
        queue,
    ),
    change(
        "queue.send",
        "Send the waiting messages to an agent now",
        Need::Terminal,
        "session",
        release,
    ),
    change(
        "queue.remove",
        "Remove one waiting message. Read queue_list first.",
        Need::Terminal,
        "session item",
        withdraw,
    ),
    read(
        "activity.list",
        "List the reviewed changes and agent runs of the last days",
        Need::Chat,
        "",
        activity,
    ),
    read(
        "groups.list",
        "List the groups of agent sessions",
        Need::Owner,
        "",
        groups,
    ),
    change(
        "group.create",
        "Create a group for agent sessions",
        Need::Owner,
        "name",
        |host, _, args| {
            let name = args.text("name");
            let change = GroupChange::Make { name: name.into() };
            host.group_change("Create group", name, change)
        },
    ),
    change(
        "group.rename",
        "Rename a group of agent sessions",
        Need::Owner,
        "group name",
        |host, _, args| {
            let group = host.group_key(args.text("group"))?;
            let name = args.text("name");
            let change = GroupChange::Rename {
                group,
                name: name.into(),
            };
            host.group_change("Rename group", name, change)
        },
    ),
    change(
        "group.remove",
        "Remove a group. Its sessions go back to their projects.",
        Need::Owner,
        "group",
        |host, _, args| {
            let name = args.text("group");
            let group = host.group_key(name)?;
            host.group_change("Remove group", name, GroupChange::Remove { group })
        },
    ),
    change(
        "group.place",
        "Move a session to a group, or back to its project without a group",
        Need::Owner,
        "session group?",
        place,
    ),
];

/// "5 min ago". A model compares it better than a timestamp.
pub(super) fn ago(at: u64) -> String {
    let minutes = super::log::now().saturating_sub(at) / 60_000;
    match minutes {
        0..=1 => "now".into(),
        2..=89 => format!("{minutes} min ago"),
        90..=2_879 => format!("{} h ago", (minutes + 30) / 60),
        _ => format!("{} days ago", minutes / 1_440),
    }
}

impl Question {
    /// One line of the session list.
    pub fn index(&self, position: usize) -> Value {
        let row = &self.rows[position];
        let short = |text: &str, most: usize| text.chars().take(most).collect::<String>();
        let mut line = json!({
            "id": format!("S{}", position + 1),
            "title": short(&row.session.title, 100),
            "computer": short(&row.host, 80),
            "agent": short(&row.agent(), 60),
            "project": short(&row.project, 80),
            "status": row.status(),
            "updated": ago(row.updated_at),
        });
        if !row.marks.open.is_empty() {
            line["requests"] = json!(row.marks.open.len());
        }
        if row.marks.queued > 0 {
            line["waitingMessages"] = json!(row.marks.queued);
        }
        if row.marks.yolo == Some(true) {
            line["yolo"] = json!(true);
        }
        if self.members.iter().any(|member| member.same(row.target())) {
            line["goalMember"] = json!(true);
        }
        line
    }
}

fn list(_: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    let (query, start) = match args.given("page") {
        Some(page) => {
            let at = Question::at(&question.lists, 'L', page)
                .ok_or_else(|| told("Use the page ID from the previous result."))?;
            question.lists[at].clone()
        }
        None => (args.text("query").to_owned(), 0),
    };
    let found: Vec<_> = (0..question.rows.len())
        .filter(|index| topics::matches(&question.rows[*index], &query))
        .collect();
    let mut sessions = Vec::new();
    let mut size = 0;
    for index in found.iter().skip(start).take(PAGE) {
        let line = question.index(*index);
        size += line.to_string().chars().count() + 1;
        if size > PAGE_TEXT && !sessions.is_empty() {
            break;
        }
        sessions.push(line);
    }
    let end = start + sessions.len();
    let mut page = json!({"matches": found.len(), "sessions": sessions});
    if end < found.len() {
        question.lists.push((query, end));
        page["next"] = json!(format!("L{}", question.lists.len()));
    }
    if !question.missing.is_empty() {
        page["notAnswering"] = json!(question.missing);
    }
    Ok(Step::Done(page))
}

fn status(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    let target = question.row(args.text("session"))?.target().clone();
    #[cfg(feature = "reach-setup")]
    if target.host.is_some() && !host.look_again(question, Duration::from_secs(3)) {
        return Ok(Step::Wait);
    }
    let row = host.row_now(question, args.text("session"))?;
    question.cite(&target);
    let position = question.position(&target).unwrap_or_default();
    let mut line = question.index(position);
    line["canSend"] = json!(row.marks.takes);
    line["canStop"] = json!(row.marks.can_stop);
    line["canChangeYolo"] = json!(row.marks.yolo.is_some());
    if let Some(reply) = &row.detail {
        line["lastReply"] = json!(reply);
    }
    Ok(Step::Done(line))
}

fn messages(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    let target = question.row(args.text("session"))?.target().clone();
    let before = match args.given("page") {
        None => None,
        Some(page) => {
            let earlier = Question::at(&question.earlier, 'H', page)
                .map(|at| &question.earlier[at])
                .filter(|earlier| earlier.target.same(&target));
            let earlier = earlier.ok_or_else(|| told("Use the page ID from the last reading."))?;
            Some(earlier.before.clone())
        }
    };
    let detail = match host.read_session(question, &target, before)? {
        Step::Done(detail) => detail,
        Step::Wait => return Ok(Step::Wait),
        Step::Settle(id) => return Ok(Step::Settle(id)),
    };
    question.cite(&target);
    let mut page = json!({
        "session": question.id(&target),
        "status": Row::from_detail(&detail).status(),
        "messages": lines(&detail.messages, READ_TEXT),
    });
    if let Some(before) = &detail.earlier {
        question.earlier.push(super::question::Earlier {
            target: target.clone(),
            before: before.clone(),
        });
        page["earlier"] = json!(format!("H{}", question.earlier.len()));
    }
    if detail.messages.is_empty() {
        page["note"] = json!("No messages yet.");
    }
    question.keep(detail);
    Ok(Step::Done(page))
}

/// Long messages give up some of their length, so all of them stay.
pub(super) fn lines(messages: &[Line], most: usize) -> Vec<Value> {
    let mut each = Detail::LINE + 1;
    let total = |each: usize| -> usize {
        let cut = |line: &Line| line.text.chars().count().min(each) + 30;
        messages.iter().map(cut).sum()
    };
    while total(each) > most && each > 80 {
        each = each * 4 / 5;
    }
    messages
        .iter()
        .map(|line| {
            let mut text: String = line.text.chars().take(each).collect();
            if text.len() < line.text.len() && !text.ends_with('…') {
                text.push('…');
            }
            json!({"from": if line.user {"user"} else {"agent"}, "text": text})
        })
        .collect()
}

fn requests(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    let target = question.row(args.text("session"))?.target().clone();
    #[cfg(feature = "reach-setup")]
    if target.host.is_some() && !host.look_again(question, Duration::from_secs(3)) {
        return Ok(Step::Wait);
    }
    let row = host.row_now(question, args.text("session"))?;
    question.cite(&target);
    if row.marks.open.is_empty() {
        let text = if row.waiting() {
            "The agent waits in its own terminal. Offer to open the session."
        } else {
            "Nothing waits for an answer in this session."
        };
        return Ok(Step::Done(json!(text)));
    }
    let list: Vec<_> = row
        .marks
        .open
        .iter()
        .map(|open| {
            let id = question.request(&target, open);
            let text: String = open.text.chars().take(400).collect();
            json!({"request": id, "kind": if open.question {"question"} else {"command"},
                "text": text, "folder": open.folder, "danger": open.danger(),
                "choices": open.choices, "canWriteAnswer": open.free,
                "canAllow": open.approve, "canRefuse": open.refuse})
        })
        .collect();
    Ok(Step::Done(json!(list)))
}

fn context(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    let target = question.row(args.text("session"))?.target().clone();
    let detail = match host.read_session(question, &target, None)? {
        Step::Done(detail) => detail,
        Step::Wait => return Ok(Step::Wait),
        Step::Settle(id) => return Ok(Step::Settle(id)),
    };
    question.cite(&target);
    let text = match detail.context {
        Some((used, most)) if most > 0 => json!({"usedTokens": used, "limitTokens": most,
            "usedPercent": (used.saturating_mul(100) / most).min(100)}),
        _ => json!("This agent does not report the size of its context."),
    };
    question.keep(detail);
    Ok(Step::Done(text))
}

fn ask(_: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    let ids = args.list("sessions");
    if ids.len() < 2 {
        return Err(told("Name at least two sessions."));
    }
    let mut replies = Vec::new();
    for id in ids.into_iter().take(togle_session::geni_work::REPLY_LIMIT) {
        let row = question.row(id)?;
        replies.push(format!("{} on {}", row.session.title, row.host));
    }
    question.replies = replies;
    Ok(Step::Done(json!(
        "The user sees these sessions as quick replies. Ask which one they mean."
    )))
}

fn show(_: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Show> {
    let target = question.row(args.text("session"))?.target().clone();
    question.cite(&target);
    Ok(Show::Session { target })
}

/// The parts that every review of a session has.
fn base(title: &str, button: &str, row: &Row) -> Review {
    let mut review = review::review(title, button, &row.host);
    review.sessions = vec![row.session.clone()];
    review
}

fn draft(review: Review, need: Need, orders: Vec<Order>) -> Draft {
    Draft {
        review,
        change: Change::Sessions(orders),
        done: String::new(),
        note: None,
        need,
    }
}

fn words(value: &str, label: &str, hint: &str) -> Option<Words> {
    Some(Words {
        label: label.into(),
        value: value.trim().to_owned(),
        hint: hint.into(),
        limit: TEXT_LIMIT,
    })
}

pub(super) fn message(
    question: &Question,
    row: &Row,
    text: &str,
    interrupt: bool,
) -> Result<Draft> {
    if !row.live() {
        return Err(told(OUTSIDE));
    }
    if !row.marks.takes {
        return Err(told(
            "This session cannot take a message now. Open it to see why.",
        ));
    }
    if interrupt && !row.marks.can_stop {
        return Err(told("No turn is running. Send the message without a stop."));
    }
    if !text.is_empty() {
        check_message(text)?;
    }
    let mut review = base(
        if interrupt {
            "Stop and send"
        } else {
            "Send message"
        },
        "Review message",
        row,
    );
    review.words = words(text, "Message", "Write a message");
    review.notes = vec![if interrupt {
        format!(
            "{} stops the turn, then sends this on your behalf. Work already done will remain.",
            question.name
        )
    } else {
        format!(
            "{} will send this on your behalf. The agent may queue it until the current turn ends.",
            question.name
        )
    }];
    if !interrupt {
        review.again = Some(Wish::Message {
            target: row.target().clone(),
        });
    }
    let text = text.trim().to_owned();
    let act = if interrupt {
        Act::Interrupt { text }
    } else {
        Act::Send { text }
    };
    Ok(draft(review, Need::Terminal, vec![Order::new(row, act)]))
}

pub(super) fn stop(row: &Row, keep: Option<&Row>) -> Result<Draft> {
    if !row.marks.can_stop {
        return Err(told("No turn is running in this session."));
    }
    let mut review = base("Stop turn", "Review stop", row);
    review.notes = vec!["Work already done will remain. A running command may finish.".into()];
    review.danger = true;
    if let Some(keep) = keep {
        review.title = "Compare sessions".into();
        review.keep = Some(Box::new(Kept {
            session: keep.session.clone(),
            said: None,
        }));
        review.confirm = "Stop this turn".into();
        review.cancel = Some("Keep both".into());
        review.notes.insert(
            0,
            "Both sessions have the same opening instruction in this project. Check the work before stopping a turn.".into(),
        );
    }
    review.again = Some(Wish::Stop {
        target: row.target().clone(),
        keep: keep.map(|row| row.target().clone()),
    });
    Ok(draft(
        review,
        Need::Terminal,
        vec![Order::new(row, Act::Stop)],
    ))
}

pub(super) fn answer(question: &Question, row: &Row, open: &Open, text: &str) -> Result<Draft> {
    if !(open.question && open.free) {
        return Err(told(if open.question {
            "Choose one of the answers that the agent offers."
        } else {
            "This is a command. Allow it once or refuse it."
        }));
    }
    if !text.is_empty() {
        check_message(text)?;
    }
    let mut review = base("Send answer", "Review answer", row);
    review.quote = Some(open.text.clone());
    review.words = words(text, "Your answer", "");
    review.notes = vec![format!("{} will send this on your behalf.", question.name)];
    review.again = Some(Wish::Reply {
        target: row.target().clone(),
        request: open.id.clone(),
        choice: None,
    });
    let act = Act::Answer {
        request: open.id.clone(),
        text: text.trim().to_owned(),
    };
    Ok(draft(review, Need::Terminal, vec![Order::new(row, act)]))
}

pub(super) fn choose(
    question: &Question,
    row: &Row,
    open: &Open,
    choice: Option<usize>,
) -> Result<Draft> {
    let text = choice
        .and_then(|choice| open.choices.get(choice))
        .filter(|_| open.question)
        .ok_or_else(|| told("Choose one of the answers that the agent offers."))?;
    let mut review = base("Send answer", "Review answer", row);
    review.quote = Some(open.text.clone());
    review.facts = vec![Fact::new("Answer", text)];
    review.notes = vec![format!("{} will send this on your behalf.", question.name)];
    review.again = Some(Wish::Reply {
        target: row.target().clone(),
        request: open.id.clone(),
        choice,
    });
    let act = Act::Answer {
        request: open.id.clone(),
        text: text.clone(),
    };
    Ok(draft(review, Need::Terminal, vec![Order::new(row, act)]))
}

pub(super) fn decide(row: &Row, open: &Open, allow: bool) -> Result<Draft> {
    let possible = if allow { open.approve } else { open.refuse };
    if open.question || !possible {
        return Err(told("Open the session to answer this request."));
    }
    let title = if allow {
        "Allow once"
    } else {
        "Refuse request"
    };
    let mut review = base(title, title, row);
    review.quote = Some(open.text.clone());
    if let Some(folder) = &open.folder {
        review.facts = vec![Fact::new("Folder", folder)];
    }
    if allow {
        review.caution = open.danger().map(str::to_owned);
        review.danger = review.caution.is_some();
    }
    review.again = Some(Wish::Decide {
        target: row.target().clone(),
        request: open.id.clone(),
        allow,
    });
    let act = Act::Decide {
        request: open.id.clone(),
        allow,
    };
    Ok(draft(review, Need::Terminal, vec![Order::new(row, act)]))
}

pub(super) fn yolo(row: &Row, enabled: bool) -> Result<Draft> {
    if row.target().host.is_some() {
        return Err(told("Change YOLO on the computer that runs the agent."));
    }
    match row.marks.yolo {
        None => return Err(told("Change this in the agent's own terminal.")),
        Some(now) if now == enabled => {
            return Err(told(if enabled {
                "YOLO is already on."
            } else {
                "YOLO is already off."
            }));
        }
        Some(_) => {}
    }
    let title = if enabled {
        "Turn YOLO on"
    } else {
        "Turn YOLO off"
    };
    let mut review = base(title, "Review YOLO change", row);
    if enabled {
        review.caution = Some(
            "The agent can run commands and change files without asking, including pending actions. Changes may be irreversible.".into(),
        );
        let pending: Vec<_> = row
            .marks
            .open
            .iter()
            .filter(|open| !open.question)
            .map(|open| open.text.as_str())
            .collect();
        review.quote = (!pending.is_empty()).then(|| pending.join("\n"));
        review.notes = vec![YOLO_TIME.into()];
        review.danger = true;
    }
    review.again = Some(Wish::Yolo {
        target: row.target().clone(),
        enabled,
    });
    Ok(draft(
        review,
        Need::Yolo,
        vec![Order::new(row, Act::Yolo { enabled })],
    ))
}

/// The same question, whatever its spaces and its end look like.
pub(super) fn same_question(open: &Open) -> String {
    let words = open.text.split_whitespace().collect::<Vec<_>>().join(" ");
    words.trim_end_matches(['?', '!', '.']).to_lowercase()
}

pub(super) fn together(question: &Question, rows: &[Row], text: &str) -> Result<Draft> {
    const CHANGED: &str = "A question changed. Review the current sessions before responding.";
    let mut orders = Vec::new();
    let mut asked: Option<String> = None;
    for row in rows {
        let [open] = row.marks.open.as_slice() else {
            return Err(told(CHANGED));
        };
        let key = same_question(open);
        if !(open.question && open.free) || asked.as_ref().is_some_and(|asked| *asked != key) {
            return Err(told(CHANGED));
        }
        asked = Some(key);
        let act = Act::Answer {
            request: open.id.clone(),
            text: text.trim().to_owned(),
        };
        orders.push(Order::new(row, act));
    }
    if !(2..=12).contains(&orders.len()) {
        return Err(told("Choose between 2 and 12 sessions."));
    }
    if !text.is_empty() {
        check_message(text)?;
    }
    let mut hosts: Vec<_> = rows.iter().map(|row| row.host.as_str()).collect();
    hosts.sort_unstable();
    hosts.dedup();
    let mut review = review::review("Answer together", "Review answer", &hosts.join(", "));
    review.quote = rows[0].marks.open.first().map(|open| open.text.clone());
    review.sessions = rows.iter().map(|row| row.session.clone()).collect();
    review.choose = true;
    review.words = words(text, "Your answer", "");
    review.confirm = format!("Send to {} sessions", orders.len());
    review.notes = vec![format!("{} will send this on your behalf.", question.name)];
    Ok(Draft {
        done: "Answered the selected questions.".into(),
        ..draft(review, Need::Terminal, orders)
    })
}

fn rename(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let row = host.row_now(question, args.text("session"))?;
    if row.target().host.is_some() {
        return Err(told("Rename this session on its own computer."));
    }
    let name = args.text("name");
    let mut review = base("Rename session", "Review name", &row);
    review.facts = vec![Fact::new("New name", name)];
    let change = GroupChange::Title {
        session: row.target().session,
        name: name.into(),
    };
    let version = host.groups.read()?.version;
    let note = Note::new("Renamed a session", format!("{name} · {}", row.host));
    let note = note.at(Show::Session {
        target: row.target().clone(),
    });
    Ok(review::action(
        review,
        Need::Owner,
        "Renamed the session.",
        Some(note),
        vec![Action::ChangeAgentGroups { version, change }],
    ))
}

fn queue(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Step<Value>> {
    let target = question.row(args.text("session"))?.target().clone();
    let detail = match host.read_session(question, &target, None)? {
        Step::Done(detail) => detail,
        Step::Wait => return Ok(Step::Wait),
        Step::Settle(id) => return Ok(Step::Settle(id)),
    };
    question.cite(&target);
    let list = json!(detail.queue);
    question.keep(detail);
    Ok(Step::Done(match list.as_array() {
        Some(list) if list.is_empty() => json!("No message waits for this agent."),
        _ => json!({"waiting": list}),
    }))
}

fn release(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let row = host.row_now(question, args.text("session"))?;
    if row.marks.queued == 0 {
        return Err(told("No message waits for this agent."));
    }
    let mut review = base("Send waiting messages", "Review message", &row);
    review.facts = vec![Fact::new("Messages", row.marks.queued.to_string())];
    let act = Order::new(&row, Act::Release);
    Ok(draft(review, Need::Terminal, vec![act]))
}

fn withdraw(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let row = host.row_now(question, args.text("session"))?;
    let index = args.position("item").unwrap_or_default();
    let text = question
        .details
        .iter()
        .find(|detail| detail.session.target.same(row.target()))
        .and_then(|detail| detail.queue.get(index))
        .ok_or_else(|| told("Read queue_list first and use a position from it."))?
        .clone();
    let mut review = base("Remove waiting message", "Review message", &row);
    review.quote = Some(text.clone());
    let act = Order::new(&row, Act::Withdraw { index, text });
    Ok(draft(review, Need::Terminal, vec![act]))
}

fn activity(host: &mut Host, question: &mut Question, _: &Args<'_>) -> Result<Step<Value>> {
    let entries = host.entries(question)?;
    let list: Vec<_> = entries
        .iter()
        .take(PAGE)
        .map(|entry| {
            let session = entry
                .session
                .as_ref()
                .and_then(|target| question.id(target));
            json!({"what": entry.label, "detail": entry.detail, "when": ago(entry.at),
                "session": session})
        })
        .collect();
    Ok(Step::Done(if list.is_empty() {
        json!("No reviewed changes yet.")
    } else {
        json!(list)
    }))
}

fn groups(host: &mut Host, _: &mut Question, _: &Args<'_>) -> Result<Step<Value>> {
    let groups = host.groups.read()?;
    let list: Vec<_> = groups
        .made
        .iter()
        .map(|group| {
            let sessions = groups.placed.values().filter(|key| **key == group.key);
            json!({"name": group.name, "sessions": sessions.count()})
        })
        .collect();
    Ok(Step::Done(if list.is_empty() {
        json!("No groups besides the projects.")
    } else {
        json!(list)
    }))
}

fn place(host: &mut Host, question: &mut Question, args: &Args<'_>) -> Result<Draft> {
    let row = host.row_now(question, args.text("session"))?;
    if row.target().host.is_some() {
        return Err(told("Move this session on its own computer."));
    }
    let name = args.given("group");
    let group = name.map(|name| host.group_key(name)).transpose()?;
    let detail = format!("{} · {}", row.session.title, name.unwrap_or("its project"));
    let change = GroupChange::Place {
        session: row.target().session,
        group,
    };
    let mut draft = host.group_change("Move session", &detail, change)?;
    draft.review.sessions = vec![row.session];
    Ok(draft)
}

impl Host {
    fn group_key(&mut self, name: &str) -> Result<String> {
        let groups = self.groups.read()?;
        let same = |group: &&togle_session::AgentGroup| {
            group.name.trim().eq_ignore_ascii_case(name.trim())
        };
        let mut found = groups.made.iter().filter(same);
        match (found.next(), found.next()) {
            (Some(group), None) => Ok(group.key.clone()),
            _ => Err(told("Use the name of one group from groups_list.")),
        }
    }

    fn group_change(&mut self, title: &str, detail: &str, change: GroupChange) -> Result<Draft> {
        let version = self.groups.read()?.version;
        let mut review = review::review(title, title, &crate::computer::label());
        review.facts = vec![Fact::new("Group", detail)];
        Ok(review::action(
            review,
            Need::Owner,
            "Updated the groups.",
            Some(Note::new("Updated groups", format!("{title} · {detail}"))),
            vec![Action::ChangeAgentGroups { version, change }],
        ))
    }

    /// Asks paired computers again when their last report is older than
    /// `age`. False while one of them still answers.
    #[cfg(feature = "reach-setup")]
    pub(super) fn look_again(&mut self, question: &Question, age: Duration) -> bool {
        let phone = question.viewer.phone();
        let fleet = &mut self.geni_work.fleet;
        fleet.refresh(&self.reach_setup, phone, age);
        fleet.settled(phone) || question.late
    }

    /// The session as it is now. A change is prepared from this state only.
    pub(super) fn row_now(&mut self, question: &mut Question, id: &str) -> Result<Row> {
        let target = question.row(id)?.target().clone();
        let row = self.current(question, &target)?;
        if let Some(position) = question.position(&target) {
            question.rows[position] = row.clone();
        }
        Ok(row)
    }

    /// A request that waits right now. Without an ID there has to be one
    /// command and nothing else to confuse it with.
    fn request_now(&mut self, question: &mut Question, args: &Args<'_>) -> Result<(Row, Open)> {
        let row = self.row_now(question, args.text("session"))?;
        let open = match args.given("request") {
            Some(id) => {
                let known = Question::at(&question.requests, 'Q', id)
                    .map(|at| &question.requests[at])
                    .filter(|(target, _)| target.same(row.target()))
                    .ok_or_else(|| told("Use a request ID from session_requests."))?;
                row.marks.open.iter().find(|open| **open == known.1)
            }
            None => {
                let mut commands = row.marks.open.iter().filter(|open| !open.question);
                commands.next().filter(|_| commands.next().is_none())
            }
        };
        let open = open
            .ok_or_else(|| told("This request changed. Read session_requests again."))?
            .clone();
        Ok((row, open))
    }

    /// The last messages of a session, here or on a paired computer.
    pub(super) fn read_session(
        &mut self,
        question: &mut Question,
        target: &GoalTarget,
        before: Option<String>,
    ) -> Result<Step<Detail>> {
        if target.host.is_some() {
            return self.read_there(question, target, before);
        }
        // Checks again that this viewer may see the session.
        let row = self.current(question, target)?;
        let id = target.session;
        if self.cli.contains_key(&id) {
            let sessions = Sessions {
                journals: &self.cli,
                groups: self.groups.read()?,
                active_jobs: Default::default(),
            };
            let terminal = question.rights.allow(Need::Terminal);
            return sessions
                .detail(id, terminal, before.as_deref())
                .map(Step::Done);
        }
        // Its record can be long, so the desk reads it without the host.
        if !question.settled.contains(&id) {
            return Ok(Step::Settle(id));
        }
        self.read_resting(&row, before.as_deref()).map(Step::Done)
    }

    /// A conversation that no agent of Togle runs now.
    pub(super) fn read_resting(&self, row: &Row, before: Option<&str>) -> Result<Detail> {
        let root = crate::codex::dev_home()?;
        let id = row.target().session;
        let (messages, earlier) = match before {
            None => {
                let chat = crate::cli::saved_chat(&root, id)?;
                (chat.messages, chat.earlier)
            }
            Some(before) => {
                let page = crate::cli::earlier_saved_chat(&root, id, before)?;
                (page.messages, page.earlier)
            }
        };
        let mut detail = Detail {
            session: row.session.clone(),
            host: row.host.clone(),
            updated_at: row.updated_at,
            marks: row.marks.clone(),
            messages: Vec::new(),
            earlier: None,
            queue: Vec::new(),
            context: None,
        };
        crate::cli::goals::excerpt(&messages, earlier, &mut detail);
        Ok(detail)
    }

    #[cfg(not(feature = "reach-setup"))]
    fn read_there(
        &mut self,
        _: &mut Question,
        _: &GoalTarget,
        _: Option<String>,
    ) -> Result<Step<Detail>> {
        Err(told("This session is no longer available."))
    }

    #[cfg(feature = "reach-setup")]
    fn read_there(
        &mut self,
        question: &mut Question,
        target: &GoalTarget,
        before: Option<String>,
    ) -> Result<Step<Detail>> {
        use crate::geni::goals::remote::Reading;
        let same = |reading: &Reading| reading.target.same(target) && reading.before == before;
        if let Some(at) = question.readings.iter().position(same) {
            return match question.readings[at].poll() {
                Some(detail) => {
                    question.readings.remove(at);
                    detail.map(Step::Done)
                }
                None => Ok(Step::Wait),
            };
        }
        let host = target.host.as_deref().unwrap_or_default();
        let computer = self
            .geni_work
            .fleet
            .computer(question.viewer.phone(), host)
            .ok_or_else(|| told("This computer is not connected."))?
            .clone();
        let reading = Reading::start(&self.reach_setup, &computer, target, before)?;
        question.readings.push(reading);
        Ok(Step::Wait)
    }
}
