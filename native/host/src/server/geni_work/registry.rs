//! Every operation that Geni can use. One line in a group's table adds one:
//! its name, its title, what it needs, its input and the function behind it.
//! A model gets the few that fit the question and finds the rest by words.
use super::{
    Host, Need, Question, Step, agents, inbox, meetings, review::Draft, schedules, sessions, setup,
    tasks, told,
};
use crate::geni::work::Tool;
use anyhow::Result;
use serde_json::{Map, Value, json};
use togle_session::geni_work::{DRAFT_LIMIT, Place, REVIEW_LIMIT, Show, Stage, TEXT_LIMIT};

const UNAVAILABLE: &str = "Unavailable in this context. Ask the user to review it in Togle.";
const INPUT: &str = "That operation is unavailable or its inputs changed. Read the relevant list or ask for clarification.";
/// Operations that a model sees at once.
const OFFERED: usize = 20;

pub(super) type Read = fn(&mut Host, &mut Question, &Args<'_>) -> Result<Step<Value>>;
pub(super) type Change = fn(&mut Host, &mut Question, &Args<'_>) -> Result<Draft>;
pub(super) type Open = fn(&mut Host, &mut Question, &Args<'_>) -> Result<Show>;

#[derive(Clone, Copy)]
enum Run {
    /// Answers at once, or after another computer has.
    Read(Read),
    /// Prepares one review. Nothing changes before a person confirms it.
    Change(Change),
    /// Leads somewhere in Togle, together with the answer.
    Open(Open),
}

pub(super) struct Operation {
    pub name: &'static str,
    pub title: &'static str,
    need: Need,
    /// Names from `FIELDS`. A question mark ends an optional one.
    fields: &'static str,
    run: Run,
}

pub(super) const fn read(
    name: &'static str,
    title: &'static str,
    need: Need,
    fields: &'static str,
    run: Read,
) -> Operation {
    let run = Run::Read(run);
    Operation {
        name,
        title,
        need,
        fields,
        run,
    }
}

pub(super) const fn change(
    name: &'static str,
    title: &'static str,
    need: Need,
    fields: &'static str,
    run: Change,
) -> Operation {
    let run = Run::Change(run);
    Operation {
        name,
        title,
        need,
        fields,
        run,
    }
}

pub(super) const fn open(
    name: &'static str,
    title: &'static str,
    need: Need,
    fields: &'static str,
    run: Open,
) -> Operation {
    let run = Run::Open(run);
    Operation {
        name,
        title,
        need,
        fields,
        run,
    }
}

const GROUPS: &[&[Operation]] = &[
    sessions::OPERATIONS,
    agents::OPERATIONS,
    schedules::OPERATIONS,
    tasks::OPERATIONS,
    meetings::OPERATIONS,
    inbox::OPERATIONS,
    setup::OPERATIONS,
];

fn all() -> impl Iterator<Item = &'static Operation> {
    GROUPS.iter().copied().flatten()
}

/// What an input may hold. The same table gives the model its schema and
/// checks what comes back.
#[derive(Clone, Copy)]
enum Kind {
    Id,
    Ids,
    Line(usize),
    Text(usize),
    Flag,
    Number(u64, u64),
    One(&'static [&'static str]),
}

const FIELDS: &[(&str, Kind, &str)] = &[
    (
        "session",
        Kind::Id,
        "Session ID from the evidence, such as S1",
    ),
    ("sessions", Kind::Ids, "Session IDs from the evidence"),
    (
        "request",
        Kind::Id,
        "Request ID from session_requests, such as Q1",
    ),
    (
        "worker",
        Kind::Id,
        "Worker ID from agents_list, such as W1. Leave it out to let Togle choose.",
    ),
    ("group", Kind::Line(80), "Name of a group from groups_list"),
    ("task", Kind::Id, "To-do ID from todo_list, such as T4"),
    (
        "schedule",
        Kind::Id,
        "Schedule ID from schedules_list, such as J4",
    ),
    (
        "meeting",
        Kind::Id,
        "Meeting ID from events_list, such as M4",
    ),
    ("update", Kind::Id, "Inbox ID from inbox_list, such as I1"),
    (
        "skill",
        Kind::Line(60),
        "Shortcut from skills_list, without the slash",
    ),
    (
        "preference",
        Kind::Id,
        "Preference ID from preferences_list, such as P1",
    ),
    ("page", Kind::Id, "Page ID from the previous result"),
    (
        "query",
        Kind::Line(120),
        "Words that all have to occur, such as a computer, an agent or a title",
    ),
    (
        "text",
        Kind::Text(TEXT_LIMIT),
        "Plain text for a person or an agent. No credentials.",
    ),
    ("title", Kind::Line(160), "Short title"),
    ("name", Kind::Line(80), "Short name"),
    ("notes", Kind::Text(2_000), "Details"),
    (
        "item",
        Kind::Number(1, 40),
        "Position in the list, counted from one",
    ),
    (
        "choice",
        Kind::Number(1, 8),
        "Position of the choice, counted from one",
    ),
    (
        "allow",
        Kind::Flag,
        "True allows it once. False refuses it.",
    ),
    (
        "enabled",
        Kind::Flag,
        "True turns it on. False turns it off.",
    ),
    (
        "done",
        Kind::Flag,
        "True checks the item off. False opens it again.",
    ),
    ("handled", Kind::Flag, "True marks it as handled"),
    (
        "linked",
        Kind::Flag,
        "True links them. False removes the link.",
    ),
    (
        "inbox",
        Kind::Flag,
        "True includes the results of the connected inbox checks",
    ),
    (
        "day",
        Kind::Line(10),
        "Date in the user's time zone, YYYY-MM-DD",
    ),
    (
        "time",
        Kind::Line(5),
        "Local time on a 24-hour clock, HH:MM",
    ),
    (
        "repeat",
        Kind::One(&["once", "daily", "weekdays"]),
        "How often it runs",
    ),
    (
        "work",
        Kind::One(&["release", "inbox", "custom"]),
        "Release check, company inbox or other work",
    ),
    (
        "area",
        Kind::One(&["agents", "meeting", "all"]),
        "Where the preference applies",
    ),
    (
        "setting",
        Kind::One(setup::SETTINGS),
        "Setting of this window",
    ),
    ("value", Kind::Line(40), "Value from settings_read"),
];

fn field(name: &str) -> Option<&'static (&'static str, Kind, &'static str)> {
    FIELDS.iter().find(|(key, ..)| *key == name)
}

/// The input of one call after every check.
#[derive(Debug)]
pub(super) struct Args<'a>(&'a Map<String, Value>);

impl<'a> Args<'a> {
    pub fn text(&self, name: &str) -> &'a str {
        self.0
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
    }

    pub fn given(&self, name: &str) -> Option<&'a str> {
        Some(self.text(name)).filter(|text| !text.is_empty())
    }

    pub fn flag(&self, name: &str) -> Option<bool> {
        self.0.get(name)?.as_bool()
    }

    /// Position in a list, counted from zero.
    pub fn position(&self, name: &str) -> Option<usize> {
        self.0.get(name)?.as_u64()?.checked_sub(1)?.try_into().ok()
    }

    pub fn list(&self, name: &str) -> Vec<&'a str> {
        self.0
            .get(name)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect()
    }
}

fn fits(kind: Kind, value: &Value) -> bool {
    let text = |most: usize, lines: bool| {
        value.as_str().is_some_and(|text| {
            text.chars().count() <= most
                && !text
                    .chars()
                    .any(|c| c.is_control() && !(lines && matches!(c, '\n' | '\t')))
                && !crate::credentials::contains_secret(text)
        })
    };
    match kind {
        Kind::Id => text(12, false),
        Kind::Ids => value.as_array().is_some_and(|list| {
            (1..=12).contains(&list.len())
                && list
                    .iter()
                    .all(|id| id.as_str().is_some_and(|id| id.len() <= 12))
        }),
        Kind::Line(most) => text(most, false),
        Kind::Text(most) => text(most, true),
        Kind::Flag => value.is_boolean(),
        Kind::Number(least, most) => value
            .as_u64()
            .is_some_and(|number| (least..=most).contains(&number)),
        Kind::One(choices) => value
            .as_str()
            .is_some_and(|choice| choices.contains(&choice)),
    }
}

impl Operation {
    fn fields(&self) -> impl Iterator<Item = (&'static str, bool)> {
        self.fields
            .split_whitespace()
            .map(|name| match name.strip_suffix('?') {
                Some(name) => (name, false),
                None => (name, true),
            })
    }

    /// A model that sends a revision, a path or an unknown field is wrong
    /// about what it can do. Nothing of such an input is used.
    fn check<'a>(&self, input: &'a Map<String, Value>) -> Option<Args<'a>> {
        let known = input.iter().all(|(name, value)| {
            self.fields().any(|(field, _)| field == name)
                && field(name).is_some_and(|(_, kind, _)| fits(*kind, value))
        });
        let complete = self.fields().all(|(name, required)| {
            let empty = || {
                input
                    .get(name)
                    .is_none_or(|value| value.as_str().is_some_and(|text| text.trim().is_empty()))
            };
            !required || !empty()
        });
        (known && complete).then_some(Args(input))
    }

    fn tool(&self) -> Tool {
        let properties: Map<_, _> = self
            .fields()
            .filter_map(|(name, _)| field(name))
            .map(|(name, kind, hint)| {
                let mut value = match kind {
                    Kind::Id => json!({"type":"string"}),
                    Kind::Ids => {
                        json!({"type":"array","items":{"type":"string"},"minItems":1,"maxItems":12})
                    }
                    Kind::Line(most) | Kind::Text(most) => {
                        json!({"type":"string","maxLength":most})
                    }
                    Kind::Flag => json!({"type":"boolean"}),
                    Kind::Number(least, most) => {
                        json!({"type":"integer","minimum":least,"maximum":most})
                    }
                    Kind::One(choices) => json!({"type":"string","enum":choices}),
                };
                value["description"] = json!(hint);
                ((*name).to_owned(), value)
            })
            .collect();
        let required: Vec<_> = self
            .fields()
            .filter_map(|(name, required)| required.then_some(name))
            .collect();
        let review = match self.run {
            Run::Change(_) => "Propose for user review only. ",
            _ => "",
        };
        Tool {
            name: self.name.replace('.', "_"),
            description: format!("{review}{}", self.title),
            input: json!({"type":"object","properties":properties,"required":required,
                "additionalProperties":false}),
        }
    }

    pub fn stage(&self) -> Stage {
        match self.name.split('.').next().unwrap_or_default() {
            "sessions" | "session" | "activity" | "queue" | "groups" | "group" => Stage::Sessions,
            "agent" | "agents" | "ai" => Stage::Usage,
            "agentCall" | "agentCalls" | "schedule" | "schedules" => Stage::Calls,
            "todo" => Stage::Tasks,
            "calendars" | "events" | "event" | "prep" => Stage::Meetings,
            "inbox" => Stage::Inbox,
            "settings" | "devices" | "skills" | "skill" | "memory" | "preferences"
            | "preference" | "habits" => Stage::Settings,
            _ => Stage::Answering,
        }
    }
}

/// Words of a person and the operations they usually mean.
const MEANINGS: &[(&[&str], &[&str])] = &[
    (
        &[
            "remember",
            "forget",
            "preference",
            "memory",
            "habit",
            "learn",
            "routine",
        ],
        &["memory.", "preference", "habits."],
    ),
    (
        &[
            "limit",
            "token",
            "quota",
            "allowance",
            "usage",
            "capacity",
            "billing",
            "reserve",
            "budget",
        ],
        &["agent.", "agents.", "geni.usage", "ai.status"],
    ),
    (
        &[
            "schedule", "weekday", "daily", "morning", "remind", "every", "later", "tomorrow",
            "job",
        ],
        &["schedule", "agentCall"],
    ),
    (
        &[
            "worker",
            "offload",
            "delegate",
            "investigate",
            "release",
            "briefing",
            "finding",
            "task",
        ],
        &["agentCall", "agents.", "agent.usage"],
    ),
    (&["inbox", "mail", "mailbox", "slack", "jira"], &["inbox."]),
    (
        &[
            "ask", "tell", "send", "reply", "answer", "respond", "message", "instruct", "forward",
            "update",
        ],
        &[
            "session.send",
            "session.reply",
            "session.choose",
            "session.requests",
            "sessions.answer",
        ],
    ),
    (
        &[
            "approve",
            "permission",
            "reject",
            "allow",
            "decline",
            "refuse",
            "decide",
            "grant",
        ],
        &["session.decide", "session.requests"],
    ),
    (
        &["queue", "queued", "steer", "outbox", "held", "waiting"],
        &["queue."],
    ),
    (
        &["start", "new", "launch", "create", "continue", "assign"],
        &["agentCall.create", "agents."],
    ),
    (
        &["folder", "group", "project", "subject", "assign", "rename"],
        &["group", "session.rename"],
    ),
    (
        &["to-do", "to-dos", "todo", "checklist", "task"],
        &["todo."],
    ),
    (
        &[
            "calendar", "invite", "meeting", "event", "prepare", "agenda", "prep", "call",
        ],
        &["event", "calendars.", "prep."],
    ),
    (&["skill", "shortcut", "slash"], &["skill"]),
    (
        &[
            "device", "phone", "connect", "pair", "desktop", "computer", "vps",
        ],
        &["devices."],
    ),
    (
        &[
            "account",
            "api",
            "model",
            "connection",
            "provider",
            "subscription",
        ],
        &["ai.", "agent."],
    ),
    (
        &[
            "setting",
            "theme",
            "appearance",
            "notification",
            "version",
            "window",
        ],
        &["settings."],
    ),
];

/// These fit most questions about agents.
const FIRST: &[&str] = &[
    "sessions.list",
    "session.status",
    "session.read",
    "session.requests",
    "session.open",
    "session.send",
    "session.reply",
    "session.decide",
    "session.stop",
    "session.yolo",
    "agentCall.create",
    "geni.insights",
    "agents.list",
    "activity.list",
];

/// "Schedules", "scheduled" and "scheduling" mean the same here.
fn stem(word: &str) -> &str {
    let word = ["ing", "ed", "s"]
        .iter()
        .find_map(|end| word.strip_suffix(end).filter(|rest| rest.len() > 2))
        .unwrap_or(word);
    word.strip_suffix('e').unwrap_or(word)
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|word| word.len() > 1)
        .map(str::to_owned)
        .collect()
}

fn score(operation: &Operation, text: &str, said: &[String], base: bool) -> i32 {
    let mut score = 0;
    if base && let Some(place) = FIRST.iter().position(|name| *name == operation.name) {
        score += 12 - place as i32 / 3;
        if matches!(operation.name, "session.read" | "sessions.list") {
            score += 14;
        }
    }
    let heard = |word: &str| {
        said.iter()
            .any(|spoken| spoken == word || stem(spoken) == stem(word))
    };
    let parts = operation.name.split(['.', '_']).map(str::to_lowercase);
    score += parts.filter(|part| part.len() > 2 && heard(part)).count() as i32 * 5;
    for (spoken, prefixes) in MEANINGS {
        if spoken.iter().any(|word| heard(word))
            && prefixes
                .iter()
                .any(|prefix| operation.name.starts_with(prefix))
        {
            score += 17;
        }
    }
    let name = operation.name.to_lowercase();
    if text.contains(&name) || text.contains(&name.replace('.', "_")) {
        score += 60;
    }
    score
        + words(operation.title)
            .iter()
            .filter(|word| word.len() > 3 && heard(word))
            .count() as i32
            * 4
}

/// The operations that fit these words best, best first.
fn ranked(question: &Question, text: &str, base: bool, most: usize) -> Vec<&'static Operation> {
    let text = text.to_lowercase();
    let said = words(&text);
    let mut list: Vec<_> = all()
        .filter(|operation| question.rights.allow(operation.need))
        .map(|operation| (score(operation, &text, &said, base), operation))
        .filter(|(score, _)| *score > 0)
        .collect();
    // The order of the tables decides between equal ones.
    list.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    list.into_iter()
        .take(most)
        .map(|(_, operation)| operation)
        .collect()
}

fn places(question: &Question) -> impl Iterator<Item = Place> {
    let phone = question.viewer.phone().is_some();
    Place::ALL
        .iter()
        .copied()
        .filter(move |place| !(phone && place.desktop_only()))
}

/// What the model can use for this question.
pub(super) fn tools(question: &Question) -> Vec<Tool> {
    let mut tools: Vec<_> = ranked(question, &question.words, true, OFFERED)
        .into_iter()
        .map(Operation::tool)
        .collect();
    let screens: Vec<_> = places(question).map(Place::key).collect();
    tools.extend([
        Tool {
            name: "geni_find".into(),
            description: "Find other operations by a few English keywords. Run one with geni_run."
                .into(),
            input: json!({"type":"object","properties":{"query":{"type":"string","maxLength":120}},
                "required":["query"],"additionalProperties":false}),
        },
        Tool {
            name: "geni_run".into(),
            description:
                "Run an operation that geni_find returned, with the input that it describes.".into(),
            input: json!({"type":"object","properties":{
                "operation":{"type":"string","maxLength":60},
                "input":{"type":"string","maxLength":5000,
                    "description":"The input as a JSON object"}},
                "required":["operation","input"],"additionalProperties":false}),
        },
        Tool {
            name: "togle_ui".into(),
            description: "Inspect this Togle window or open one destination with the reply. Optional draft text for new_job, new_meeting, new_todo, new_skill and goal. Back closes the current detail. Review opens the single pending proposal. The last navigation wins. It submits nothing and takes no URLs, selectors or code.".into(),
            input: json!({"type":"object","properties":{
                "action":{"type":"string","enum":["inspect","open","back","review"]},
                "screen":{"type":"string","enum":screens},
                "draft":{"type":"string","maxLength":DRAFT_LIMIT}},
                "required":["action"],"additionalProperties":false}),
        },
        Tool {
            name: "geni_skill".into(),
            description:
                "Read the instructions of one built-in setup skill by its name, without the slash."
                    .into(),
            input: json!({"type":"object","properties":{"name":{"type":"string","maxLength":40}},
                "required":["name"],"additionalProperties":false}),
        },
    ]);
    tools
}

pub(super) enum Call {
    /// The answer needs nothing from the host.
    Said(String),
    Run(&'static Operation, Map<String, Value>),
}

impl Call {
    pub fn read(name: &str, input: &Value, question: &mut Question) -> Result<Self> {
        let empty = Map::new();
        let input = input.as_object().unwrap_or(&empty);
        let text = |key: &str| {
            input
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
        };
        Ok(match name {
            "geni_find" => Self::Said(find(question, text("query"))),
            "geni_skill" => Self::Said(
                crate::geni::work::prompt::skill(text("name"))
                    .map_or_else(crate::geni::work::prompt::skill_index, str::to_owned),
            ),
            "togle_ui" => Self::Said(interface(
                question,
                text("action"),
                text("screen"),
                text("draft"),
            )),
            "geni_run" => {
                let input = match &input.get("input") {
                    Some(Value::String(text)) => {
                        serde_json::from_str(text).map_err(|_| told(INPUT))?
                    }
                    Some(Value::Object(input)) => input.clone(),
                    _ => Map::new(),
                };
                Self::operation(question, text("operation"), input)?
            }
            name => Self::operation(question, name, input.clone())?,
        })
    }

    fn operation(question: &Question, name: &str, input: Map<String, Value>) -> Result<Self> {
        let operation = all()
            .find(|row| row.name == name || row.name.replace('.', "_") == name)
            .filter(|row| question.rights.allow(row.need))
            .ok_or_else(|| told(UNAVAILABLE))?;
        if operation.check(&input).is_none() {
            return Err(told(INPUT));
        }
        Ok(Self::Run(operation, input))
    }
}

fn find(question: &mut Question, query: &str) -> String {
    if query.is_empty() || query.chars().count() > 120 {
        return "Use a few keywords.".into();
    }
    let found = ranked(question, query, false, 8);
    if found.is_empty() {
        return "No matching operation is available here.".into();
    }
    let list: Vec<_> = found
        .iter()
        .map(|operation| {
            let tool = operation.tool();
            json!({"operation":tool.name,"description":tool.description,
                "input":tool.input["properties"],"required":tool.input["required"]})
        })
        .collect();
    format!("Now available through geni_run: {}", json!(list))
}

fn interface(question: &mut Question, action: &str, screen: &str, draft: &str) -> String {
    const WRONG: &str = "Choose an available screen and supported action.";
    match action {
        "inspect" => {
            let screens: Vec<_> = places(question).map(Place::key).collect();
            json!({"device": if question.viewer.phone().is_some() {"phone"} else {"desktop"},
                "screens":screens,"proposals":question.drafts.len(),"pending":question.show})
            .to_string()
        }
        "open" => {
            let Some(place) =
                Place::named(screen).filter(|place| places(question).any(|known| known == *place))
            else {
                return WRONG.into();
            };
            let draft = Some(draft).filter(|text| !text.is_empty());
            if draft.is_some_and(|text| {
                !place.takes_draft()
                    || text.chars().count() > DRAFT_LIMIT
                    || crate::credentials::contains_secret(text)
            }) {
                return WRONG.into();
            }
            question.show = Some(Show::Open {
                place,
                draft: draft.map(str::to_owned),
            });
            format!("Will show {} with the reply.", place.label())
        }
        "back" => {
            question.show = Some(Show::Back);
            "Will go back one level.".into()
        }
        "review" if question.drafts.len() == 1 => {
            // The host gives the review its number after the answer.
            question.show = Some(Show::Review {
                ticket: String::new(),
            });
            "Will open the proposal for review.".into()
        }
        "review" => "Make one proposal first.".into(),
        _ => WRONG.into(),
    }
}

impl Host {
    /// Runs one operation. The input was checked before the host was locked.
    pub(super) fn operate(
        &mut self,
        question: &mut Question,
        operation: &'static Operation,
        input: &Map<String, Value>,
    ) -> Result<Step<Value>> {
        // The permission may be another one since the model chose it.
        question.require(operation.need)?;
        let input = operation.check(input).ok_or_else(|| told(INPUT))?;
        match operation.run {
            Run::Read(run) => run(self, question, &input),
            Run::Open(run) => {
                let show = run(self, question, &input)?;
                if let Show::Open { place, .. } = &show
                    && place.desktop_only()
                    && question.viewer.phone().is_some()
                {
                    let host = crate::computer::label();
                    return Err(told(format!("Open {} on {host}.", place.label())));
                }
                question.show = Some(show);
                Ok(Step::Done(json!("Togle will show it with the reply.")))
            }
            Run::Change(run) => {
                if question.drafts.len() >= REVIEW_LIMIT {
                    return Err(told("A user must review the existing suggestions first."));
                }
                let draft = run(self, question, &input)?;
                let part = draft.review.open;
                question.drafts.push(draft);
                Ok(Step::Done(json!(if part {
                    "The review can't show all of the request, so it offers to open the session. Nothing was executed. Do not say that it was done."
                } else {
                    "Proposed for review. Nothing was executed. Do not say that it was done."
                })))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::question::{Rights, Viewer};
    use super::*;
    use std::collections::BTreeSet;
    use std::path::Path;

    fn question(words: &str) -> Question {
        let mut question = Question::new(Viewer::Window(1), "context", Path::new("."), words);
        question.rights = Rights::ALL;
        question
    }

    fn offered(words: &str) -> Vec<&'static str> {
        ranked(&question(words), words, true, OFFERED)
            .into_iter()
            .map(|operation| operation.name)
            .collect()
    }

    #[test]
    fn every_operation_has_one_name_and_known_fields() {
        let mut names = BTreeSet::new();
        for operation in all() {
            assert!(names.insert(operation.name), "{}", operation.name);
            assert!(operation.name.contains('.'), "{}", operation.name);
            for (name, _) in operation.fields() {
                assert!(field(name).is_some(), "{}: {name}", operation.name);
            }
            let tool = operation.tool();
            assert!(tool.name.len() <= 40 && !tool.name.contains('.'));
            assert_eq!(tool.input["additionalProperties"], false);
            let review = tool
                .description
                .starts_with("Propose for user review only.");
            assert_eq!(review, matches!(operation.run, Run::Change(_)));
        }
        assert!(names.len() > 60);
        for name in FIRST {
            assert!(names.contains(name), "{name}");
        }
        for (_, prefixes) in MEANINGS {
            for prefix in *prefixes {
                let known = names.iter().any(|name| name.starts_with(prefix));
                assert!(known, "{prefix}");
            }
        }
    }

    #[test]
    fn words_bring_their_operations_into_the_first_list() {
        for (words, wanted) in [
            ("What is Codex doing?", "session.read"),
            ("Tell Codex to add a test", "session.send"),
            ("Approve the command", "session.decide"),
            ("Pause the morning job", "schedule.setEnabled"),
            ("Mark the release note to-do as done", "todo.setDone"),
            ("Remember that I prefer short answers", "preference.add"),
            ("How much of my limit is left?", "agent.usage"),
            ("Delegate a release check", "agentCall.create"),
            ("Prepare my next meeting", "prep.create"),
            ("Anything urgent in my inbox?", "inbox.list"),
            ("Which shortcuts do I have?", "skills.list"),
        ] {
            assert!(offered(words).contains(&wanted), "{words}");
        }
        let list = tools(&question("Hello"));
        assert!(list.len() <= OFFERED + 4);
        let names: Vec<_> = list.iter().map(|tool| tool.name.as_str()).collect();
        assert!(names.ends_with(&["geni_find", "geni_run", "togle_ui", "geni_skill"]));
    }

    #[test]
    fn an_input_is_used_only_when_all_of_it_is_known() {
        let mut question = question("Tell Codex to continue");
        let mut call = |name: &str, input: Value| Call::read(name, &input, &mut question);
        assert!(matches!(
            call("session_send", json!({"session":"S1","text":"Continue"})),
            Ok(Call::Run(operation, _)) if operation.name == "session.send"
        ));
        for input in [
            json!({"session":"S1"}),
            json!({"session":"S1","text":"  "}),
            json!({"session":"S1","text":"Continue","version":"abc"}),
            json!({"session":["S1"],"text":"Continue"}),
            json!({"session":"S1","text":"x".repeat(TEXT_LIMIT + 1)}),
            json!({"session":"S1","text":"password=example-secret-value"}),
            json!({"session":"S1","text":"\u{1b}[2J"}),
        ] {
            assert!(call("session_send", input.clone()).is_err(), "{input}");
        }
        assert!(call("shell_run", json!({})).is_err());
        let input = json!({"operation":"todo_list","input":"{}"});
        assert!(matches!(
            call("geni_run", input),
            Ok(Call::Run(operation, _)) if operation.name == "todo.list"
        ));
        let Ok(Call::Said(found)) = call("geni_find", json!({"query":"rename a group"})) else {
            panic!("no list");
        };
        assert!(found.contains("group_rename"));
    }

    #[test]
    fn a_phone_sees_only_what_its_owner_allowed() {
        let mut phone = question("Stop the menu agent and open the devices page");
        phone.rights = Rights::of([(Need::Chat, true), (Need::Terminal, false)]);
        let names: Vec<_> = tools(&phone).into_iter().map(|tool| tool.name).collect();
        assert!(names.contains(&"session_read".to_owned()));
        assert!(!names.contains(&"session_stop".to_owned()));
        assert!(Call::read("session_stop", &json!({"session":"S1"}), &mut phone).is_err());
    }

    #[test]
    fn navigation_waits_for_the_answer_and_submits_nothing() {
        let mut question = question("Schedule a job");
        let mut ui = |input: Value| match Call::read("togle_ui", &input, &mut question) {
            Ok(Call::Said(text)) => text,
            _ => panic!("no answer"),
        };
        assert_eq!(
            ui(json!({"action":"open","screen":"new_job","draft":"Check the tests"})),
            "Will show Schedule a job with the reply."
        );
        assert!(ui(json!({"action":"open","screen":"C:/x"})).starts_with("Choose an available"));
        assert!(ui(json!({"action":"open","screen":"usage","draft":"x"})).starts_with("Choose"));
        assert_eq!(ui(json!({"action":"review"})), "Make one proposal first.");
        assert!(matches!(
            question.show,
            Some(Show::Open {
                place: Place::NewJob,
                draft: Some(_)
            })
        ));
    }
}
