//! Several Geni sessions can lead the agent of a task. Someone chooses which of
//! them opens. The list stands in the place of the task until then. Ask Geni
//! has the same list with every session, and the ways to the Inbox and the
//! Calendar.
use super::super::{
    Phone,
    navigation::Tab,
    task_list::{self, SessionLink},
};
use eframe::egui::Ui;
use togle_native_terminal::{
    lend,
    pages::accounts::Area,
    pages::library::{self, Library, LibraryAction, Mark, Row, Section},
    theme::palette,
    ui::take_back,
    view,
};
use togle_session::team as wire;

pub(super) struct Choice {
    /// The agent of the task.
    agent: SessionLink,
    query: String,
}

/// What someone looks at in the list over Ask Geni.
#[derive(Default)]
pub(super) struct Shelf {
    section: Section,
    query: String,
}

/// The area that a section of the list stands for.
fn area_of(section: Section) -> Area {
    match section {
        Section::Calendar => Area::Calendar,
        _ => Area::Inbox,
    }
}

impl super::Team {
    pub(in crate::phone) fn close_library(&mut self) {
        self.shelf = None;
    }

    /// Asks which of the Geni sessions of this agent to open.
    pub(in crate::phone) fn choose(&mut self, agent: SessionLink) {
        self.listed = None;
        self.choice = Some(Choice {
            agent,
            query: String::new(),
        });
    }

    pub(in crate::phone) fn chooses(&self) -> bool {
        self.choice.is_some()
    }

    /// Someone went to another page. A session that stays open doesn't lead
    /// back to a task from there, and nobody chooses one anymore.
    pub(in crate::phone) fn leave_task(&mut self) {
        self.choice = None;
        if let Some(session) = &mut self.session {
            session.task = None;
        }
    }
}

impl Phone {
    /// Opens a Geni session from the task on the screen. Its way back leads to
    /// that task.
    pub(in crate::phone) fn open_lead(&mut self, ctx: &eframe::egui::Context, lead: u64) {
        let task = task_list::current_review(ctx, self.personal_tasks.as_ref());
        self.select_tab(ctx, Tab::Agents);
        self.team.open(lead);
        if let Some(session) = &mut self.team.session {
            session.task = task;
        }
    }

    /// Shows the Geni sessions over Ask Geni.
    pub(in crate::phone) fn browse_geni(&mut self, ctx: &eframe::egui::Context) {
        self.team.listed = None;
        self.team.shelf = Some(Shelf::default());
        ctx.request_repaint();
    }

    /// Draws the Geni sessions while they cover Ask Geni.
    pub(in crate::phone) fn show_library(&mut self, ui: &mut Ui) -> bool {
        if !self.geni.open {
            self.team.shelf = None;
        }
        let open = self.team.shelf.is_some();
        lend::open(
            self,
            |phone| &mut phone.team.shelf,
            |phone, shelf| phone.draw_library(ui, shelf),
        );
        open
    }

    /// Draws them, and says whether they stay.
    fn draw_library(&mut self, ui: &mut Ui, shelf: &mut Shelf) -> bool {
        let ctx = ui.ctx().clone();
        let host = self.team.host.as_deref().unwrap_or_default();
        let rows = match shelf.section {
            Section::Geni => {
                let all: Vec<_> = self.team.leads.iter().map(|lead| lead.session).collect();
                let computer = (self.agents.host(host).name, self.agents.is_silent(host));
                rows(&self.team.leads, &all, computer, &shelf.query)
            }
            // The conversations about messages stay on the computers.
            _ => Vec::new(),
        };
        let page = Library {
            section: shelf.section,
            live: false,
            query: &mut shelf.query,
            convert: false,
            converts: false,
            task: false,
            meeting: false,
            rows,
            pinned: Vec::new(),
            rest: 0,
            typing: ctx.memory(|memory| memory.has_focus(library::search_id())),
        };
        let place = ui.available_rect_before_wrap();
        let p = palette(ui.visuals());
        let mut actions = view::show(ui, place, library::panel(p, true, page)).actions;
        if take_back(&ctx) {
            actions.push(LibraryAction::Back);
        }
        ctx.request_repaint_after(super::WAITS);
        for action in actions {
            ctx.request_repaint();
            match action {
                LibraryAction::Back => return false,
                LibraryAction::Close => {
                    let below = self.project.map_or(Tab::Agents, Tab::Project);
                    self.select_tab(&ctx, below);
                    return false;
                }
                LibraryAction::Section(section) => {
                    shelf.section = section;
                    shelf.query.clear();
                }
                LibraryAction::NewLead => {
                    self.new_geni_session(&ctx);
                    return false;
                }
                LibraryAction::Ask(section) => {
                    self.manage_area(&ctx, area_of(section));
                    return false;
                }
                LibraryAction::Accounts(section) => {
                    self.pick_account(&ctx, area_of(section));
                    return false;
                }
                LibraryAction::Open(key) => {
                    if let Ok(lead) = key.parse() {
                        self.select_tab(&ctx, Tab::Agents);
                        self.team.open(lead);
                        return false;
                    }
                }
                _ => {}
            }
        }
        true
    }

    /// The form of a new Geni session, or why this phone can't start one.
    fn new_geni_session(&mut self, ctx: &eframe::egui::Context) {
        let host = self.team.host.clone();
        if self.team.starts_on(host.as_deref()) {
            self.select_tab(ctx, Tab::Agents);
            self.team.start();
            return;
        }
        let name = host.map_or_else(
            || "your computer".to_owned(),
            |host| self.agents.host(&host).name.to_owned(),
        );
        self.geni
            .refuse(format!("This phone can’t start Geni sessions on {name}."));
    }

    /// Draws the list to choose from, while there is something to choose.
    pub(in crate::phone) fn show_lead_choice(&mut self, ui: &mut Ui) -> bool {
        let open = self.team.chooses();
        lend::open(
            self,
            |phone| &mut phone.team.choice,
            |phone, choice| phone.draw_lead_choice(ui, choice),
        );
        open
    }

    /// Draws it, and says whether someone still has to choose.
    fn draw_lead_choice(&mut self, ui: &mut Ui, choice: &mut Choice) -> bool {
        let ctx = ui.ctx().clone();
        let host = self.team.host.as_deref().unwrap_or_default();
        let among = self
            .task_feeds
            .leads_of(&choice.agent.host, &choice.agent.session);
        let rows = rows(
            &self.team.leads,
            &among,
            (self.agents.host(host).name, self.agents.is_silent(host)),
            &choice.query,
        );
        let page = Library {
            section: Section::Geni,
            live: false,
            query: &mut choice.query,
            convert: false,
            converts: false,
            task: true,
            meeting: false,
            rows,
            pinned: Vec::new(),
            rest: 0,
            typing: ctx.memory(|memory| memory.has_focus(library::search_id())),
        };
        let place = ui.available_rect_before_wrap();
        let p = palette(ui.visuals());
        let mut actions = view::show(ui, place, library::panel(p, true, page)).actions;
        if take_back(&ctx) {
            actions.push(LibraryAction::Close);
        }
        let action = actions.pop();
        if action.is_some() {
            ctx.request_repaint();
        }
        match action {
            Some(LibraryAction::Back) => self.select_tab(&ctx, Tab::Geni),
            Some(LibraryAction::Close) => {}
            Some(LibraryAction::Open(key)) => {
                if let Ok(lead) = key.parse() {
                    self.open_lead(&ctx, lead);
                }
            }
            _ => return true,
        }
        false
    }
}

/// The Geni sessions among these that match the words of the search.
fn rows(
    leads: &[wire::Lead],
    among: &[u64],
    (computer, offline): (&str, bool),
    query: &str,
) -> Vec<Row> {
    let query = query.trim().to_lowercase();
    let row = |lead: &wire::Lead| {
        let maker = lead.provider.label();
        let words = format!("{} {computer} {maker}", lead.name);
        let detail = match () {
            () if offline => "Offline".to_owned(),
            () if lead.paused => "Paused".to_owned(),
            () => format!("{} linked", lead.members.len()),
        };
        words.to_lowercase().contains(&query).then(|| Row {
            key: lead.session.to_string(),
            mark: Mark::Geni,
            title: lead.name.clone(),
            about: format!("{maker} · {computer} · {detail}"),
            can: Ok(()),
            pinned: None,
        })
    };
    let leads = leads.iter().filter(|lead| among.contains(&lead.session));
    leads.filter_map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_sessions_of_the_agent_are_there_to_choose() {
        let lead = |session: u64, name: &str, paused: bool| -> wire::Lead {
            serde_json::from_value(serde_json::json!({
                "session": session, "name": name, "purpose": "Ship it.", "revision": 1,
                "paused": paused, "provider": "codex", "status": "ready",
                "members": [{"session": 8}, {"session": 9}],
            }))
            .expect("a Geni session")
        };
        let leads = [
            lead(7, "Friday release", false),
            lead(20, "Export audit", true),
            lead(30, "Another team", false),
        ];
        let named = |query: &str, offline: bool| {
            let rows = rows(&leads, &[7, 20], ("Studio PC", offline), query);
            let rows = rows.into_iter().map(|row| (row.title, row.about));
            rows.collect::<Vec<_>>()
        };
        let all = [
            ("Friday release", "Codex · Studio PC · 2 linked"),
            ("Export audit", "Codex · Studio PC · Paused"),
        ];
        let all = all.map(|(title, about)| (title.to_owned(), about.to_owned()));
        assert_eq!(named("", false), all);
        assert_eq!(named(" AUDIT ", false), all[1..]);
        assert_eq!(named("another", false), []);
        assert!(named("", true).iter().all(|row| row.1.ends_with("Offline")));
    }
}
