//! Read-only agent lists. A row's label is never used to resolve a destination.
use super::{
    GoalView, Request,
    view::{Press, put, small},
};
use crate::{
    pages::settings::{Act, Block, Field, Line, Part},
    theme::Palette,
    ui::{AgentMark, SessionNames, Symbol, title_without_provider},
    view::{self, block, icon, press, strong, tool_mark},
};
use egui::{Align, Ui};
use togle_session::{
    geni_workspace::progress,
    goals::{GoalSession, GoalState},
};

/// This value can only be produced by a matching host reply to an explicit tap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionLocation {
    pub host: Option<String>,
    pub session: u64,
    pub terminal: bool,
    pub process: Option<u32>,
}

fn group(state: GoalState) -> &'static str {
    match state {
        GoalState::Waiting => "Needs a decision",
        GoalState::Terminal => "Needs attention",
        GoalState::Working => "Working",
        GoalState::Idle => "Recent",
    }
}

pub(in crate::ui::assistant) fn matches(
    row: &GoalSession,
    host: &str,
    title: &str,
    query: &str,
) -> bool {
    if query.trim().is_empty() {
        return true;
    }
    // A remote project already includes the name supplied by the local roster.
    let host = if row.target.host.is_some() { "" } else { host };
    let search = format!(
        "{host} {title} {} {} {} {} online",
        row.agent.label(),
        row.project,
        row.state.label(),
        group(row.state)
    );
    let search = progress::folded(&search);
    progress::folded(query)
        .split_whitespace()
        .all(|word| search.contains(word))
}

/// The agent and the computer that a message goes to. A paired session's
/// project already starts with its computer.
pub fn runs_on(row: &GoalSession, title: &str, host: &str) -> String {
    let agent = row.agent.label();
    match (&row.target.host, row.project == title) {
        (Some(_), _) => format!("{agent} · {}", row.project),
        (None, true) => format!("{agent} · {host}"),
        (None, false) => format!("{agent} · {host} · {}", row.project),
    }
}

/// A session with an arrow at its end. A press leads to it. Without one it
/// can't be opened now.
pub(in crate::ui::assistant) fn line<'a, K: 'a>(
    p: &'static Palette,
    session: &GoalSession,
    (title, detail): (&str, &str),
    label: String,
    to: Option<K>,
) -> Line<'a, K> {
    let words = block().grow().min_w(0.).text_align(Align::Min).kids([
        strong(p, title).px(13.5).line(1.3),
        view::small(p, detail).mt(4.),
    ]);
    let row = press(p)
        .wide()
        .gap(10.)
        .pad((11., 8.))
        .m((4., 0.))
        .kids([
            tool_mark(p, AgentMark::from(session.agent), 18.),
            words,
            icon(Symbol::Right, 14.),
        ])
        .label(label)
        .id((session.target.key(), &session.target.version));
    Line::Own(match to {
        Some(to) => row.on(Act::Press(to)),
        None => row.disabled(true),
    })
}

/// The sessions of the current goal.
pub(super) fn linked(
    ui: &mut Ui,
    view: &GoalView,
    host: &str,
    search: &mut String,
    enabled: bool,
) -> Option<Press> {
    let mut about = Vec::new();
    if let Some(title) = &view.title {
        about.push(Part::Line(Line::Strong(title.clone())));
    }
    about.push(small(view.progress()));
    let field = Field::new("Find sessions", search).hint("Search sessions and devices");
    about.push(Part::Line(field.into()));
    put(ui, "about", about);

    let names = SessionNames::new(
        view.sessions
            .iter()
            .map(|row| (row.target.key(), &row.title)),
    );
    let linked = view.linked.iter();
    let rows: Vec<_> = linked.filter_map(|target| view.session(target)).collect();
    let scope = progress::select(search, host, rows.iter().copied());
    let mut block = Block::default();
    for (index, row) in rows.into_iter().enumerate() {
        let key = row.target.key();
        let title = title_without_provider(names.display(&key, &row.title), Some(row.agent));
        let kept = scope
            .as_ref()
            .map_or_else(|| matches(row, host, title, search), |scope| scope[index]);
        if !kept {
            continue;
        }
        let (action, to) = match row.review {
            Some(id) => ("Review blocker", Press::Decide(id)),
            None => {
                let open = Request::Open {
                    target: row.target.clone(),
                    at: Some(view.at.clone()),
                };
                ("Open session", Press::Send(open, false))
            }
        };
        let detail = format!("{} · {}", runs_on(row, title, host), row.state.label());
        block = block.line(line(
            view::colors(ui),
            row,
            (title, &detail),
            format!("{action} {title}"),
            enabled.then_some(to),
        ));
    }
    let list: Part<'_, Press> = if !block.is_empty() {
        block.into()
    } else if search.trim().is_empty() {
        small("No shared sessions.")
    } else {
        small("No matching sessions are available.")
    };
    put(ui, "sessions", vec![list])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn updates_are_explicit_and_matching_combines_fields() {
        for (text, expected) in [
            ("/Updates", Some("")),
            ("  /updates  Claude Work  ", Some("Claude Work")),
            ("Show agent updates?", Some("")),
            ("/updates2", None),
            ("Do you have updates?", None),
            ("🚀🚀🚀", None),
        ] {
            assert_eq!(progress::updates_command(text), expected);
        }
        let row = GoalSession {
            target: togle_session::goals::GoalTarget {
                host: None,
                session: 12,
                version: "hidden".into(),
            },
            title: "Price".into(),
            project: "Pricing".into(),
            agent: togle_session::Provider::Claude,
            state: GoalState::Idle,
            can_send: false,
            review: None,
        };
        assert!(matches(
            &row,
            "Laptop",
            "Price 2",
            "2 laptop idle CLAUDE pricing"
        ));
        assert!(!matches(&row, "Laptop", "Price 2", "hidden"));
        assert!(!matches(&row, "Laptop", "Price 2", "working"));
        let mut paired = row;
        paired.target.host = Some("private-key".into());
        paired.project = "VPS · Pricing".into();
        assert!(matches(&paired, "Laptop", "Price 2", "VPS pricing idle"));
        assert!(!matches(&paired, "Laptop", "Price 2", "Laptop"));
        assert!(!matches(&paired, "Laptop", "Price 2", "private-key"));
    }
}
