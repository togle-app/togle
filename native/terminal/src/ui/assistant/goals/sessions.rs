//! Read-only agent lists. A row's label is never used to resolve a destination.
use super::{Density, Request, progress};
use crate::{
    theme::{palette, semibold},
    ui::{
        Icon, SessionNames, age,
        lines::{Passage, format},
        page::{Card, Field, Item, SmallStyle, Words, small_button},
        title_without_provider,
    },
};
use egui::{
    Color32, FontId, Rect, Response, Sense, Ui, Vec2, WidgetInfo, WidgetType, text::LayoutJob, vec2,
};
use togle_session::{
    AttentionId,
    goals::{GoalSession, GoalState, GoalView, SessionUpdate, UPDATE_LIMIT},
};

/// This value can only be produced by a matching host reply to an explicit tap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionLocation {
    pub host: Option<String>,
    pub session: u64,
    pub terminal: bool,
    pub process: Option<u32>,
}

#[derive(Default)]
pub(super) struct Browser {
    pub rows: Option<Vec<SessionUpdate>>,
    pub partial: bool,
    pub query: String,
    all: bool,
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

/// The dot of a session in its state.
pub(in crate::ui::assistant) fn color(ui: &Ui, state: GoalState) -> Color32 {
    let colors = palette(ui.visuals());
    match state {
        GoalState::Waiting => colors.wait,
        GoalState::Working => colors.accent,
        GoalState::Idle => colors.ok,
        GoalState::Terminal => colors.danger,
    }
}

/// The agent and the computer that runs it. A paired session's project
/// starts with its computer.
pub(super) fn runner(row: &GoalSession, host: &str) -> String {
    let device = match row.target.host {
        Some(_) => row.project.split(" · ").next().unwrap_or_default(),
        None => host,
    };
    format!("{} · {device}", row.agent.label())
}

/// The agent and the computer that a message goes to. A paired session's
/// project already starts with its computer.
pub(in crate::ui::assistant) fn runs_on(row: &GoalSession, title: &str, host: &str) -> String {
    let agent = row.agent.label();
    match (&row.target.host, row.project == title) {
        (Some(_), _) => format!("{agent} · {}", row.project),
        (None, true) => format!("{agent} · {host}"),
        (None, false) => format!("{agent} · {host} · {}", row.project),
    }
}

pub(super) enum Selection {
    Review(AttentionId),
    Open(Request),
}

struct Row<'a> {
    session: &'a GoalSession,
    title: &'a str,
    detail: Option<&'a str>,
    updated: u64,
}

impl Row<'_> {
    fn label(&self) -> String {
        let action = if self.session.review.is_some() {
            "Review blocker"
        } else {
            "Open session"
        };
        format!("{action} {}", self.title)
    }

    fn open(&self, at: Option<&str>) -> Selection {
        self.session.review.map_or_else(
            || {
                Selection::Open(Request::Open {
                    target: self.session.target.clone(),
                    at: at.map(str::to_owned),
                })
            },
            Selection::Review,
        )
    }
}

impl Browser {
    pub(super) fn new(query: &str) -> Self {
        Self {
            query: query.into(),
            ..Self::default()
        }
    }

    fn search(&mut self, ui: &mut Ui, density: Density) {
        let hint = match density {
            Density::Desktop => "Search sessions and devices",
            Density::Touch => "Agent, project or device",
        };
        Field::search("Find sessions", hint).show(ui, density, &mut self.query);
    }

    /// The sessions of the current goal.
    pub(super) fn linked(
        &mut self,
        ui: &mut Ui,
        density: Density,
        host: &str,
        view: &GoalView,
        enabled: bool,
    ) -> Option<Selection> {
        if let Some(title) = &view.title {
            Words::Title.show(ui, density, title);
        }
        Words::Note.show(ui, density, view.progress());
        self.search(ui, density);
        let names = SessionNames::new(
            view.sessions
                .iter()
                .map(|row| (row.target.key(), &row.title)),
        );
        let sessions = || view.linked.iter().filter_map(|target| view.session(target));
        let rows = self.select(&names, host, sessions().map(|row| (row, None, 0)));
        if rows.is_empty() {
            self.nothing(ui, density);
            return None;
        }
        let touch = density == Density::Touch;
        let list = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let mut selected = None;
            for (index, row) in rows.iter().enumerate() {
                let (session, label) = (row.session, row.label());
                let about = format!(
                    "{} · {}",
                    runs_on(session, row.title, host),
                    session.state.label()
                );
                let item = Item::new(row.title, &about).label(&label);
                let item = if touch {
                    item.agent(session.agent).divided(index > 0)
                } else {
                    item.state(color(ui, session.state))
                };
                let id = (&session.target.version, session.target.key());
                if ui
                    .push_id(id, |ui| item.show(ui, density, enabled))
                    .inner
                    .clicked()
                {
                    selected = Some(row.open(Some(&view.at)));
                }
            }
            selected
        };
        match density {
            Density::Touch => Card::Plain.show(ui, density, list),
            Density::Desktop => ui.scope(|ui| list(ui)).inner,
        }
    }

    /// What every shared session did last, the waiting ones first.
    pub(super) fn updates(
        &mut self,
        ui: &mut Ui,
        density: Density,
        host: &str,
        enabled: bool,
    ) -> Option<Selection> {
        Words::Note.show(ui, density, "From shared sessions. No messages sent.");
        let updates = self.rows.take()?;
        if self.partial {
            let partial = "Some updates are unavailable. Showing the sessions shared right now.";
            Words::Note.show(ui, density, partial);
        }
        self.search(ui, density);
        let names = SessionNames::new(
            updates
                .iter()
                .map(|row| (row.session.target.key(), &row.session.title)),
        );
        let sessions = updates
            .iter()
            .map(|row| (&row.session, row.detail.as_deref(), row.updated_at));
        let rows = self.select(&names, host, sessions);
        if rows.is_empty() {
            self.nothing(ui, density);
        }
        let mut selected = None;
        for part in rows.chunk_by(|one, next| one.session.state == next.session.state) {
            let name = group(part[0].session.state);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                counted(ui, density, name, part.len());
                for row in part {
                    let id = (&row.session.target.version, row.session.target.key());
                    let pressed = ui.push_id(id, |ui| update(ui, density, host, row, enabled));
                    if pressed.inner.clicked() {
                        selected = Some(row.open(None));
                    }
                }
            });
        }
        let more = updates.len() > UPDATE_LIMIT && !self.all && self.query.trim().is_empty();
        let all = "View all sessions";
        if more && small_button(ui, density, all, SmallStyle::Quiet, enabled).clicked() {
            self.all = true;
        }
        self.rows = Some(updates);
        selected
    }

    fn nothing(&self, ui: &mut Ui, density: Density) {
        let empty = if self.query.trim().is_empty() {
            "No shared sessions."
        } else {
            "No matching sessions are available."
        };
        Words::Note.show(ui, density, empty);
    }

    /// The rows that the search keeps.
    fn select<'a>(
        &self,
        names: &'a SessionNames,
        host: &str,
        rows: impl Iterator<Item = (&'a GoalSession, Option<&'a str>, u64)> + Clone,
    ) -> Vec<Row<'a>> {
        let limit = if self.all || !self.query.trim().is_empty() {
            usize::MAX
        } else {
            UPDATE_LIMIT
        };
        let scope = progress::select(&self.query, host, rows.clone().map(|(row, _, _)| row));
        rows.enumerate()
            .filter_map(|(index, (session, detail, updated))| {
                let title = names.display(&session.target.key(), &session.title);
                let title = title_without_provider(title, Some(session.agent));
                let kept = scope.as_ref().map_or_else(
                    || matches(session, host, title, &self.query),
                    |scope| scope[index],
                );
                kept.then_some(Row {
                    session,
                    title,
                    detail,
                    updated,
                })
            })
            .take(limit)
            .collect()
    }
}

/// The name of a group with the number of its rows.
fn counted(ui: &mut Ui, density: Density, name: &str, count: usize) {
    let colors = palette(ui.visuals());
    let (size, line, above, below) = match density {
        Density::Desktop => (13., 19., 4., 6.),
        Density::Touch => (15., 20., 6., 0.),
    };
    let mut job = LayoutJob::default();
    job.append(name, 0., format(semibold(size), colors.ink, line));
    let small = FontId::proportional(12.);
    job.append(&count.to_string(), 8., format(small, colors.muted, line));
    let words = Passage::styled(ui, job, semibold(size), colors.ink);
    ui.add_space(above);
    let size = vec2(ui.available_width(), words.height());
    let (place, response) = ui.allocate_exact_size(size, Sense::hover());
    let label = format!("{name} · {count}");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, label.as_str()));
    words.paint(ui, place.min);
    ui.add_space(below);
}

/// One session: its title opens it, and its last words follow below.
fn update(ui: &mut Ui, density: Density, host: &str, row: &Row<'_>, enabled: bool) -> Response {
    let colors = palette(ui.visuals());
    let touch = density == Density::Touch;
    let (side, gap, link, line) = if touch {
        (23., 10., 14., 16.)
    } else {
        (16., 9., 13., 19.)
    };
    let session = row.session;
    let plain = FontId::proportional;
    let before = side + gap;
    let room = ui.available_width() - before;
    let title = Passage::new(
        ui,
        row.title,
        semibold(13.),
        colors.accent,
        line,
        room - link - 6.,
    );
    let mut about = runs_on(session, row.title, host);
    if session.state == GoalState::Idle {
        about = format!("{about} · {}", session.state.label());
        if row.updated > 0 {
            let now = chrono::Utc::now().timestamp_millis().max(0) as u64;
            about = format!("{about} · {}", age(row.updated, now));
        }
    }
    let about = Passage::new(ui, about, plain(12.), colors.muted, 17., room);
    let (size, line) = if touch { (14., 21.) } else { (13., 19.) };
    let detail = row
        .detail
        .map(|text| Passage::new(ui, text, plain(size), colors.ink, line, room));
    let below = detail.as_ref().map_or(0., |detail| 4. + detail.height());
    let height = 20. + title.height() + 2. + about.height() + below;
    let size = vec2(ui.available_width(), height);
    let (place, response) = ui.allocate_exact_size(size, Sense::click());
    let label = row.label();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label.as_str()));
    if !ui.is_rect_visible(place) {
        return response;
    }
    if enabled && (response.is_pointer_button_down_on() || !touch && response.hovered()) {
        ui.painter().rect_filled(place, 7, colors.raised);
    }
    let mark = Rect::from_min_size(place.min + vec2(0., 10.), Vec2::splat(side));
    Icon::from(session.agent).paint(ui, mark, colors.ink);
    let mut at = place.min + vec2(before, 10.);
    let end = at + title.end() + vec2(5. + link / 2., 0.);
    let mark = Rect::from_center_size(end, Vec2::splat(link));
    Icon::External.paint(ui, mark, colors.accent);
    let next = title.height() + 2.;
    title.paint(ui, at);
    at.y += next;
    let next = about.height() + 4.;
    about.paint(ui, at);
    at.y += next;
    if let Some(detail) = detail {
        detail.show(ui, at, response.id.with("detail"));
    }
    response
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
