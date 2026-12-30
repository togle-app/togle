//! What the pages about agents say and offer. Only typed host results can
//! create their controls. Every proposed change opens a separate review.
//! Reading a page never applies a proposal.
use super::{Data, Go, Insight, Open, Page, Press, Wish};
use crate::{
    pages::settings::{Act, Block, Button, Field, Line, Part, show_parts},
    ui::{
        asked::{answer, code, named},
        assistant::goals,
        title_without_provider,
    },
    view::{self, *},
};
use egui::Ui;
use std::hash::Hash;
use togle_session::{
    collab::Writer,
    geni_work::{Detail, Entry, Open as Waits},
    goals::{GoalSession, SessionUpdate},
};

/// Shows some parts of a page and returns the first press. `key` tells them
/// from the others on it.
pub(super) fn put(ui: &mut Ui, key: impl Hash, parts: Vec<Part<'_, Press>>) -> Option<Press> {
    if parts.is_empty() {
        return None;
    }
    show_parts(ui, key, parts).into_iter().next()
}

pub(super) fn heading<'a>(ui: &Ui, words: &str) -> Part<'a, Press> {
    Part::Own(h2(view::colors(ui), words))
}

pub(super) fn note<'a>(words: impl Into<String>) -> Part<'a, Press> {
    Part::Line(Line::Small(words.into()))
}

pub(super) fn warning<'a>(words: impl Into<String>) -> Part<'a, Press> {
    Part::Line(Line::Warning(words.into()))
}

/// Buttons whose words can come from an agent, beside each other.
fn ways<'a>(ways: Vec<El<'a, Act<Press>>>) -> Line<'a, Press> {
    Line::Own(row().wrap().kids(ways))
}

/// A session with an arrow at its end. A press leads to it.
pub(super) fn session_line<'a>(
    ui: &Ui,
    session: &GoalSession,
    detail: &str,
    to: Press,
) -> Line<'a, Press> {
    let title = title_without_provider(&session.title, Some(session.agent));
    let label = format!("Open session {title} · {detail}");
    goals::session_line(view::colors(ui), session, (title, detail), label, Some(to))
}

/// Exact words of an agent, such as a command.
pub(super) fn exact<'a>(ui: &Ui, words: &str, command: bool) -> Line<'a, Press> {
    let p = view::colors(ui);
    Line::Own(if command {
        code(p, words)
    } else {
        text(words).px(13.5).line(1.55).ink(p.ink).selectable()
    })
}

impl Open {
    pub(super) fn reading(&self, data: &Data<'_>) -> bool {
        self.problem.is_none()
            && match &self.page {
                Page::Session { detail, .. } => detail.is_none(),
                Page::Sessions { .. } => data.sessions.is_none(),
                Page::Wish(_) => true,
                Page::Review(_) => false,
                Page::Insight(_) => {
                    data.problem.is_none() && data.overview.is_none_or(|o| o.checking)
                }
            }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        data: &Data<'_>,
        enabled: bool,
        seen: &mut Vec<String>,
    ) -> Option<Press> {
        ui.spacing_mut().item_spacing.y = 17.;
        let problem = self.problem.as_ref().map(warning);
        put(ui, "problem", problem.into_iter().collect());
        match &mut self.page {
            Page::Wish(wish) if self.problem.is_some() => {
                let again = Press::Again(wish.clone());
                let again = Button::new(Look::Outline, "Prepare another review", again);
                let again = Line::Buttons(vec![again.when(enabled)]);
                put(ui, "again", vec![Part::Line(again)])
            }
            Page::Wish(_) => put(ui, "waits", vec![note("Preparing the review…")]),
            Page::Review(form) => form.show(ui, data),
            Page::Sessions { search } => {
                let field = Field::new("Find sessions", search).hint("Agent, project or device");
                let mut parts = vec![heading(ui, "Agent sessions"), Part::Line(field.into())];
                parts.extend(missing(data.missing));
                put(ui, "search", parts);
                let found = sessions(ui, data.sessions?, search, data.host);
                put(ui, "sessions", vec![found])
            }
            Page::Session { detail, .. } => {
                let detail = detail.as_deref()?;
                session(ui, detail, enabled && self.problem.is_none())
            }
            Page::Insight(id) => {
                let problem = data.problem.map(warning);
                put(ui, "overview", problem.into_iter().collect());
                let overview = data.overview?;
                let mut parts: Vec<_> = missing(&overview.missing).into_iter().collect();
                let found = overview.insights.iter().find(|row| row.id == *id);
                let Some(row) = found else {
                    parts.push(note("This decision is no longer waiting."));
                    return put(ui, "gone", parts);
                };
                seen.push(row.id.clone());
                parts.extend(insight(ui, row, data.host, enabled));
                put(ui, ("insight", &row.id), parts)
            }
        }
    }
}

fn missing<'a>(names: &[String]) -> Option<Part<'a, Press>> {
    (!names.is_empty()).then(|| note(format!("No reply from {}", names.join(", "))))
}

/// Adds the entries that the list does not have, the newest first.
pub(super) fn join(list: &mut Vec<Entry>, entries: Vec<Entry>) {
    let known = list.len();
    for entry in entries {
        if !list[..known].contains(&entry) {
            list.push(entry);
        }
    }
    list.sort_by_key(|entry| std::cmp::Reverse(entry.at));
}

/// Everything about one alert, with what someone can do about it.
fn insight(ui: &Ui, row: &Insight, host: &str, enabled: bool) -> Vec<Part<'static, Press>> {
    let mut parts = vec![
        heading(ui, &row.title),
        note(row.kind.words()),
        Part::About(row.detail.clone()),
    ];
    if !row.sources.is_empty() {
        let lines = row.sources.iter().map(|source| {
            let about = about(source, host, source.state.label());
            session_line(ui, source, &about, Press::Read(source.target.clone()))
        });
        parts.push(Block::default().lines(lines).into());
    }
    let mut buttons = Vec::new();
    if row.wish.is_some() || row.show.is_some() {
        buttons.push(Button::new(Look::Primary, &row.action, act(row)));
    }
    if let Some(later) = &row.later {
        let wish = Press::Wish(later.wish.clone());
        buttons.push(Button::new(Look::Outline, &later.label, wish));
    }
    let dismiss = Press::Dismiss(row.id.clone());
    buttons.push(Button::new(Look::Text, "Dismiss", dismiss));
    let buttons = buttons.into_iter().map(|button| button.when(enabled));
    parts.push(Part::Line(Line::Buttons(buttons.collect())));
    parts
}

/// What the button of an alert does. An alert about sessions alone has none.
pub(super) fn act(insight: &Insight) -> Option<Press> {
    let wish = insight.wish.clone().map(Press::Wish);
    wish.or_else(|| insight.show.clone().map(|show| Press::Go(Go::Show(show))))
}

/// "Codex · Studio · Files · Working"
fn about(row: &GoalSession, host: &str, status: &str) -> String {
    let title = title_without_provider(&row.title, Some(row.agent));
    format!("{} · {status}", goals::runs_on(row, title, host))
}

fn sessions(ui: &Ui, rows: &[SessionUpdate], search: &str, host: &str) -> Part<'static, Press> {
    let mut block = Block::default();
    for row in rows {
        let session = &row.session;
        let title = title_without_provider(&session.title, Some(session.agent));
        if !goals::matches(session, host, title, search) {
            continue;
        }
        let status = row.marks.as_ref().map_or_else(
            || session.state.label(),
            |marks| marks.status(session.state),
        );
        let about = about(session, host, status);
        let read = Press::Read(session.target.clone());
        block = block.line(session_line(ui, session, &about, read));
    }
    if !block.is_empty() {
        return block.into();
    }
    note(if search.trim().is_empty() {
        "No sessions to show."
    } else {
        "No matching sessions."
    })
}

/// One session, read without opening it.
fn session(ui: &mut Ui, detail: &Detail, enabled: bool) -> Option<Press> {
    let row = &detail.session;
    let marks = &detail.marks;
    // A press that began on another state of the session means nothing here.
    let key = (&row.target.version, row.target.key(), &marks.turn);
    ui.push_id(key, |ui| {
        let head = session_head(ui, detail, enabled);
        let mut pressed = put(ui, "about", head);
        for open in &marks.open {
            let question = question(ui, detail, open, enabled);
            let answered = put(ui, ("waits", &open.id), vec![Part::Line(question)]);
            pressed = pressed.or(answered);
        }
        let changed = put(ui, "actions", session_actions(detail, enabled));
        let words = session_words(ui, detail);
        put(ui, "messages", words);
        pressed.or(changed)
    })
    .inner
}

fn session_head(ui: &Ui, detail: &Detail, enabled: bool) -> Vec<Part<'static, Press>> {
    let p = view::colors(ui);
    let (row, marks) = (&detail.session, &detail.marks);
    let title = title_without_provider(&row.title, Some(row.agent));
    let open = (!marks.resting).then(|| {
        let open = btn(p, Look::Outline, "Open agent").disabled(!enabled);
        open.on(Act::Press(Press::Go(Go::Session(row.target.clone()))))
    });
    let head = view::row().kid(h2(p, title).grow().min_w(0.)).maybe(open);
    let runner = goals::runs_on(row, title, &detail.host);
    let account = marks
        .account
        .as_ref()
        .map_or(String::new(), |account| format!(" · {account}"));
    let status = marks.status(row.state);
    vec![
        Part::Own(head),
        note(format!("{runner}{account} · {status}")),
    ]
}

/// What someone can do with the session, without what it waits for.
fn session_actions(detail: &Detail, enabled: bool) -> Vec<Part<'static, Press>> {
    let (target, marks) = (&detail.session.target, &detail.marks);
    let mut buttons = Vec::new();
    if marks.takes {
        let wish = Wish::Message {
            target: target.clone(),
        };
        buttons.push(Button::new(
            Look::Primary,
            "Write a message",
            Press::Wish(wish),
        ));
    }
    if marks.can_stop {
        let wish = Wish::Stop {
            target: target.clone(),
            keep: None,
        };
        buttons.push(Button::new(Look::Danger, "Stop turn", Press::Wish(wish)));
    }
    if let Some(on) = marks.yolo {
        let words = if on {
            "Turn off auto-approval"
        } else {
            "Review auto-approval"
        };
        let wish = Wish::Yolo {
            target: target.clone(),
            enabled: !on,
        };
        buttons.push(Button::new(Look::Text, words, Press::Wish(wish)));
    }
    if buttons.is_empty() {
        return Vec::new();
    }
    let buttons = buttons.into_iter().map(|button| button.when(enabled));
    vec![Part::Line(Line::Buttons(buttons.collect()))]
}

/// The messages that wait and the latest ones.
fn session_words(ui: &Ui, detail: &Detail) -> Vec<Part<'static, Press>> {
    let p = view::colors(ui);
    let said = |words: &str| text(words).px(13.5).line(1.55).ink(p.body).selectable();
    let mut parts = Vec::new();
    if !detail.queue.is_empty() {
        let lines = detail
            .queue
            .iter()
            .map(|words| Line::Own(said(words).mb(8.)));
        parts.push(Block::new("Queued messages").lines(lines).into());
    }
    if !detail.messages.is_empty() {
        let lines = detail.messages.iter().map(|line| {
            // Another agent wrote it into this chat.
            let (writer, words) = match line.user {
                true => Writer::for_display(line.sender.as_deref(), &line.text),
                false => (Writer::Person, &*line.text),
            };
            let other = writer.place();
            let who = match (&other, line.user) {
                (Some(other), _) => other.as_str(),
                (None, true) => "You",
                (None, false) => detail.session.agent.label(),
            };
            let line = block().mb(12.);
            Line::Own(line.kids([small(p, who).mb(3.), said(words)]))
        });
        parts.push(Block::new("Latest messages").lines(lines).into());
    }
    parts
}

/// Something that the session waits with. A person can allow only what this
/// shows whole.
fn question(ui: &Ui, detail: &Detail, open: &Waits, enabled: bool) -> Line<'static, Press> {
    let p = view::colors(ui);
    let target = &detail.session.target;
    let mut lines = vec![Line::Strong(if open.question {
        "Waiting for an answer".into()
    } else {
        "Waiting for approval".into()
    })];
    if let Some(folder) = open.place() {
        lines.push(Line::Own(named(p, "Folder", folder)));
    }
    lines.push(exact(ui, open.words(), !open.question));
    if let Some(danger) = open.danger() {
        lines.push(Line::Warning(danger.into()));
    }
    let part = open.unseen();
    if let Some(why) = part {
        lines.push(Line::Warning(why.words().into()));
    }
    let way = |look, words: &str, press| {
        let way = answer(p, look, words).disabled(!enabled);
        way.on(Act::Press(press))
    };
    let mut buttons = Vec::new();
    if part.is_some() {
        let open = Press::Go(Go::Session(target.clone()));
        buttons.push(way(Look::Primary, "Open session", open));
    }
    let reply = |choice| {
        Press::Wish(Wish::Reply {
            target: target.clone(),
            request: open.id.clone(),
            choice,
        })
    };
    for (index, words) in open.offers().iter().enumerate() {
        buttons.push(way(Look::Outline, words, reply(Some(index))));
    }
    if open.writes() {
        let look = match part {
            Some(_) => Look::Outline,
            None => Look::Primary,
        };
        buttons.push(way(look, "Write an answer", reply(None)));
    }
    for (available, allow, words) in [
        (open.allows(), true, "Review approval"),
        (open.refuse, false, "Review refusal"),
    ] {
        if available {
            let decide = Press::Wish(Wish::Decide {
                target: target.clone(),
                request: open.id.clone(),
                allow,
            });
            buttons.push(way(Look::Outline, words, decide));
        }
    }
    lines.push(ways(buttons));
    Line::Review(lines)
}
